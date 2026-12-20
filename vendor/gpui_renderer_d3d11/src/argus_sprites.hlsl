// Sample a monochrome or subpixel atlas tile as if surrounded by a transparent
// border of its own. The shared atlas packs glyphs and SVG icons without
// padding and wraps at texture edges, so transformed sprites whose outer pixel
// centers fall within half a source texel of the tile boundary must clamp to
// the tile's outer texel centers and fade across that half-texel ring.
// Stationary glyphs and 2x SVGs sample at >= 0.5 texels inside the tile, where
// `weights == 1` and `clamp` is a no-op.
float sample_atlas_tile_border(float2 texel, float4 tile_bounds, float2 atlas_size, out float2 uv) {
    float2 edge = min(texel - tile_bounds.xy, tile_bounds.zw - texel);
    float2 weights = saturate(edge + 0.5);
    uv = clamp(texel, tile_bounds.xy + 0.5, tile_bounds.zw - 0.5) / atlas_size;
    return weights.x * weights.y;
}

// The value of a monochrome or subpixel atlas tile at `texel`. A stationary
// sprite's pixels lie on the centres of its tile's texels and take those
// texels' own values: the interpolated coordinate is a rounding error off the
// centre, by an amount that depends on where on the target the sprite is
// drawn, and the linear filter then mixed in up to 1/256 of the next texel.
// The same glyph drawn at two places differed by a level on a few pixels, on
// its edges above all, where the next texel is empty or full; a frame that
// copies a list's pixels from where they were drawn before it scrolled
// (scroll_copy.rs) then differed from a complete paint.
float4 sample_atlas_tile(float2 texel, float4 tile_bounds, float2 atlas_size) {
    float2 off_centre = abs(frac(texel) - 0.5);
    if (max(off_centre.x, off_centre.y) < 1.0 / 64.0) {
        return t_sprite.Load(int3(floor(texel), 0));
    }
    float2 uv;
    float border = sample_atlas_tile_border(texel, tile_bounds, atlas_size, uv);
    return t_sprite.Sample(s_sprite, uv) * border;
}

struct PolychromeSprite {
    uint order;
    uint pad;
    AtlasTile tile;
    uint grayscale;
    float opacity;
    Bounds bounds;
    Bounds content_mask;
    Corners corner_radii;
    uint coverage_tint;
};

// The straight sRGB ink of a coverage image's packed tint.
float3 coverage_ink(uint tint) {
    return float3((tint >> 16) & 255u, (tint >> 8) & 255u, tint & 255u) / 255.0;
}

// A chart with one ink stores its alpha in R8. Tint after filtering so that
// all area samples, including the transparent border, have the same weights.
float4 tint_coverage(float4 filtered, uint tint) {
    if (tint == 0u) return filtered;
    return float4(coverage_ink(tint) * filtered.r, filtered.r);
}

// The nearest 8-bit level. Shader output to an 8-bit target may pass through
// half precision first, which turns a value 0.014 above a half step (a fill
// row of 48.514) to the level below where the blender keeps it above.
float4 to_unorm8(float4 color) {
    return round(saturate(color) * 255.0) / 255.0;
}

// A coverage image's filtered alpha as the 8-bit level the blender receives.
// Two texel rows of a 2x raster average to half a level at each step of a
// fill; the bias settles those ties alike in every filter, whose sums differ
// in the last bits, rather than leaving them to the output conversion.
float coverage_alpha(float alpha) {
    return floor(saturate(alpha) * 255.0 + (0.5 - 1.0 / 256.0)) / 255.0;
}

// Source-over of a coverage image's ink with its `coverage_alpha`, as the
// straight-alpha blend state for its batches computes it (`coverage_blend` in
// directx_renderer.rs). The blender converts its source to the target's 8 bits
// first: a premultiplied ink rounded apart from its alpha made a fill's
// gradient step back and forth between rows. The exact ink leaves one rounding.
float4 over_coverage(float3 ink, float alpha, float4 below) {
    precise float4 result = float4(ink * alpha + below.rgb * (1.0 - alpha), alpha + below.a * (1.0 - alpha));
    return to_unorm8(result);
}

// The ink a coverage image blends with on window row `row` (a local surface's
// rows are moved by `target_origin`; a scroll copy moves the ink by whole
// periods only, `DITHER_ROWS` in scene_cache.rs), moved so that the
// blend lands up to a level away from its exact value before rounding. A
// fill's gradient spans a few dozen levels over hundreds of rows, and rounded
// alike on every row it showed as bands. The thresholds follow the
// bit-reversed row (an ordered dither over 256 rows) and none depends on the
// column, so a composed strip and a complete paint agree wherever the strip
// moves. The ink carries the offset: the blender's other input, the pixel
// below, is unknown here, and one 8-bit alpha step moves a channel by less
// than a level. Each channel moves into its range, down from a light ink and
// up from a dark one, so that an ink at 255 or 0 is not clipped to half the
// dither; the fill shifts by half a level on average. Opaque ink stays exact.
float3 dithered_ink(float3 ink, float alpha, uint row) {
    if (alpha >= 1.0) return ink;
    float threshold = (float(reversebits(row) >> 24) + 0.5) / 256.0;
    float3 offset = threshold - step(0.5, ink);
    return to_unorm8(float4(ink + offset / (255.0 * max(alpha, 1.0 / 255.0)), 0.0)).rgb;
}

// Integrate the 2x chart raster on the target pixel rows. Quarter-pixel X
// phases limit interpolation error when moving an scRGB surface over SDR UI.
cbuffer ChartFilterParams : register(b2) {
    int2 chart_tile_origin;
    int2 chart_tile_size;
    int2 chart_update_offset;
    float chart_first_y;
    float chart_y_scale;
    int chart_first_x;
    int chart_backdrop_x;
    int chart_screen_y;
    uint chart_precompose;
    int2 chart_foreground_origin;
    uint chart_coverage_tint;
    // Samples per pixel for uniform strips (`precompose <= 1`); block pitch
    // (`columns + 2`) for 1:1 phase blocks, or 0 for sparse per-column lanes.
    uint chart_samples_per_pixel;
};

// A strip of five vertices, the last two at one corner: `draw_filter_quad`
// in chart_composition.rs explains why the quad is not drawn with four.
float4 chart_filter_vertex(uint id : SV_VertexID) : SV_Position {
    id = min(id, 3u);
    return float4((id & 1u) ? 1.0 : -1.0, (id & 2u) ? -1.0 : 1.0, 0.0, 1.0);
}

float4 chart_backdrop_vertex(uint id : SV_VertexID) : SV_Position {
    return chart_filter_vertex(id);
}

// Each fragment checks part of a screen column. The readback combines the
// bands' flags, so tall plots can scan many rows in parallel.
float4 chart_backdrop_fragment(float4 position : SV_Position) : SV_Target {
    if ((chart_precompose & 0x40000000u) != 0u) {
        int2 p = int2(position.xy) - chart_update_offset;
        float4 foreground = t_foreground.Load(int3(p - chart_foreground_origin, 0));
        return foreground + t_prefix.Load(int3(p, 0)) * (1.0 - foreground.a);
    }
    int x = int(position.x);
    bool has_foreground = (chart_precompose & 0x80000000u) != 0u;
    uint changed = 0u;
    int first_y = (int(position.y) - chart_update_offset.y) * chart_update_offset.x;
    int end_y = min(first_y + chart_update_offset.x, chart_tile_size.y);
    [loop] for (int y = first_y; y < end_y; ++y) {
        int2 p = chart_tile_origin + int2(x, y);
        float4 pixel = t_prefix.Load(int3(p, 0));
        if (pixel.a != 1.0) return float4(2.0 / 255.0, 0, 0, 1);
        // Bits 0/2 include the foreground. Bits 3/5 describe the prefix
        // alone so both placements can use this same readback.
        if (x > 0 && any(pixel != t_prefix.Load(int3(p - int2(1,0), 0)))) changed |= 9u;
        if (any(pixel != t_prefix.Load(int3(chart_first_x, p.y, 0)))) changed |= 36u;
        if (has_foreground) {
            float4 foreground = t_foreground.Load(int3(p - chart_foreground_origin, 0));
            if (x > 0 && any(foreground != t_foreground.Load(int3(p - int2(1,0) - chart_foreground_origin, 0)))) changed |= 1u;
            if (any(foreground != t_foreground.Load(int3(int2(chart_first_x, p.y) - chart_foreground_origin, 0)))) changed |= 4u;
        }
    }
    return float4(float(changed) / 255.0, 0, 0, 1);
}

float4 chart_filter_fragment(float4 position : SV_Position) : SV_Target {
    uint precompose = chart_precompose & 0x7fffffffu;
    int2 pixel = int2(position.xy) - chart_update_offset;
    int column = 0;
    float center_x;
    float x_scale = round(chart_y_scale);
    if (precompose > 1u) {
        uint px = uint(pixel.x);
        if (chart_samples_per_pixel != 0u) {
            // Each eighth-pixel scroll phase is stored as a 1:1 block of all
            // columns in the strip, padded by one neighbor column per side.
            column = int(px % chart_samples_per_pixel) - 1;
            int phase = int(px / chart_samples_per_pixel);
            center_x = (x_scale / 8.0) * float(chart_first_x + 8 * column + phase);
        } else {
            // Sparse virtual-surface corrections store eighth-pixel phases per
            // column so an isolated exception touches only its own tiles.
            column = int(px / precompose);
            center_x = (x_scale / 8.0) * float(chart_first_x + 8 * column + int(px % precompose));
        }
    } else {
        float phase = chart_samples_per_pixel == 1u ? 0.5 : 0.0;
        center_x = (x_scale / float(chart_samples_per_pixel)) * (float(chart_first_x + pixel.x) + phase);
    }
    float center_y = chart_first_y + float(pixel.y) * chart_y_scale;
    float low = center_y - 0.5 * chart_y_scale;
    int first = int(floor(low));
    float left = center_x - 0.5 * x_scale;
    float4 value = 0.0;
    [unroll] for (int dy = 0; dy < 4; ++dy) {
        int y = first + dy;
        float weight = max(0.0, min(low + chart_y_scale, float(y + 1)) - max(low, float(y)));
        [unroll] for (int dx = 0; dx < 3; ++dx) {
            int x = int(floor(left)) + dx;
            float wx = saturate(min(left + x_scale, float(x + 1)) - max(left, float(x)));
            int2 texel = int2(x, y);
            if (all(texel >= 0) && all(texel < chart_tile_size))
                value += t_sprite.Load(int3(chart_tile_origin + texel, 0)) * (wx * weight);
        }
    }
    float4 filtered = tint_coverage(value / (x_scale * chart_y_scale), chart_coverage_tint);
    // Match the normal sprite's antialiased rectangle at fractional image edges.
    float edge_x = min(center_x, float(chart_tile_size.x) - center_x) / x_scale;
    float edge_y = min(center_y, float(chart_tile_size.y) - center_y) / chart_y_scale;
    filtered *= saturate(0.5 + min(edge_x, edge_y));
    if (precompose != 0u) {
        uint prefix_width, prefix_height;
        t_prefix.GetDimensions(prefix_width, prefix_height);
        int3 screen = int3(
            clamp(chart_backdrop_x + column, 0, int(prefix_width) - 1),
            chart_screen_y + pixel.y,
            0
        );
        float3 backdrop = t_prefix.Load(screen).rgb;
        // Blend as a complete paint does, so that the two never alternate
        // between differently rounded pixels.
        float3 result;
        if (chart_coverage_tint != 0u) {
            float alpha = coverage_alpha(filtered.a);
            float3 ink = dithered_ink(coverage_ink(chart_coverage_tint), alpha, uint(screen.y));
            result = over_coverage(ink, alpha, float4(backdrop, 1.0)).rgb;
        } else {
            precise float4 source = to_unorm8(filtered);
            result = to_unorm8(float4(source.rgb + backdrop * (1.0 - source.a), 1.0)).rgb;
        }
        if ((chart_precompose & 0x80000000u) != 0u) {
            float4 foreground = t_foreground.Load(int3(screen.xy - chart_foreground_origin, 0));
            result = to_unorm8(float4(foreground.rgb + result * (1.0 - foreground.a), 1.0)).rgb;
        }
        return float4(result, 1.0);
    }
    float3 color = filtered.rgb / max(filtered.a, 1e-8);
    // The FP16 composition surface is linear scRGB; the atlas is sRGB.
    float3 decoded = color <= 0.04045 ? color / 12.92 : pow(abs((color + 0.055) / 1.055), 2.4);
    return float4(decoded * filtered.a, filtered.a);
}

struct PolychromeSpriteVertexOutput {
    nointerpolation uint sprite_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float2 atlas_size: TEXCOORD1;

};

struct PolychromeSpriteFragmentInput {
    nointerpolation uint sprite_id: TEXCOORD0;
    float4 position: SV_Position;
    nointerpolation float2 atlas_size: TEXCOORD1;
};

StructuredBuffer<PolychromeSprite> poly_sprites: register(t1);

PolychromeSpriteVertexOutput polychrome_sprite_vertex(uint vertex_id: SV_VertexID, uint instance_id: SV_InstanceID) {
    float2 unit_vertex = float2(float(vertex_id & 1u), 0.5 * float(vertex_id & 2u));
    uint sprite_id = batch_start_index + instance_id;
    PolychromeSprite sprite = poly_sprites[sprite_id];
    Bounds drawing_bounds = sprite.bounds;
    if (compose_prefix != 0u) {
        drawing_bounds.origin = max(floor(sprite.content_mask.origin), float2(0.0, 0.0));
        drawing_bounds.size = min(ceil(sprite.content_mask.origin + sprite.content_mask.size), global_viewport_size) - drawing_bounds.origin;
    }
    ClippedVertex clipped = clip_to_mask(unit_vertex, drawing_bounds, sprite.content_mask);
    float4 device_position = to_device_position_impl(compose_prefix != 0u
        ? drawing_bounds.origin + unit_vertex * drawing_bounds.size : clipped.position);
    float2 atlas_size;
    t_sprite.GetDimensions(atlas_size.x, atlas_size.y);

    PolychromeSpriteVertexOutput output;
    output.position = device_position;
    output.atlas_size = atlas_size;
    output.sprite_id = sprite_id;

    return output;
}

// Argus: `PolychromeSprite::pad` set to this asks for area filtering. It marks
// a raster drawn at fractional device coordinates, usually from more texels
// than pixels (a chart curve rasterized at twice the device resolution and
// translated on every frame); see `Window::paint_image_subpixel`.
static const uint SPRITE_AREA_FILTER = 1u;
static const uint SPRITE_PREMULTIPLIED_AREA_FILTER = 2u;
static const uint SPRITE_IN_SCENE_AREA_FILTER = 3u;
static const uint SPRITE_STATIC_AREA_FILTER = 4u;

// The texels under the pixel's footprint, each weighted by the part of the
// footprint it covers and premultiplied before they are averaged: the
// box-filtered coverage of the raster at any subpixel position. Bilinear
// sampling of a 2x raster point-samples at some positions (stair-stepped
// edges that change as the raster moves) and mixes straight colours with the
// transparent black around a stroke (dark fringes). The footprint is at least
// one texel, so a magnified raster interpolates linearly instead of showing
// blocks, and at most three. Texels outside the tile count as transparent.
// The color and alpha remain premultiplied through filtering and composition.
float4 sample_area(float2 position, Bounds bounds, AtlasTile tile, bool premultiplied) {
    float2 texels = float2(tile.bounds.size) / bounds.size;
    float2 footprint = clamp(texels, 1.0, 3.0);
    float2 tile_lo = float2(tile.bounds.origin);
    float2 tile_hi = tile_lo + float2(tile.bounds.size);
    float2 center = tile_lo + (position - bounds.origin) * texels;
    float2 lo = center - footprint * 0.5;
    float2 hi = center + footprint * 0.5;
    float2 first = floor(lo);
    float4 sum = float4(0.0, 0.0, 0.0, 0.0);
    [unroll] for (int j = 0; j < 4; j++) {
        float y = first.y + float(j);
        float wy = saturate(min(y + 1.0, hi.y) - max(y, lo.y));
        [unroll] for (int i = 0; i < 4; i++) {
            float x = first.x + float(i);
            float wx = saturate(min(x + 1.0, hi.x) - max(x, lo.x));
            float weight = wx * wy;
            if (weight > 0.0 && x >= tile_lo.x && x < tile_hi.x && y >= tile_lo.y && y < tile_hi.y) {
                float4 texel = t_sprite.Load(int3(int(x), int(y), 0));
                sum += (premultiplied ? texel : float4(texel.rgb * texel.a, texel.a)) * weight;
            }
        }
    }
    sum /= footprint.x * footprint.y;
    return sum;
}

struct AreaAxis {
    float2 position;
    float2 weight;
};

// Pair adjacent box-filter weights into hardware linear samples. Each axis
// needs at most two samples for a footprint of one to three source texels.
AreaAxis area_axis(float center, float footprint, float tile_lo, float tile_hi) {
    float lo = center - footprint * 0.5;
    float hi = center + footprint * 0.5;
    float first = floor(lo);
    float4 at = first + float4(0.0, 1.0, 2.0, 3.0);
    float4 weight = saturate(min(at + 1.0, hi) - max(at, lo));
    weight *= float4(at >= tile_lo) * float4(at < tile_hi);
    float2 pairs = float2(weight.x + weight.y, weight.z + weight.w);
    AreaAxis axis;
    axis.position = first + float2(0.5, 2.5) + float2(weight.y, weight.w) / max(pairs, 0.000001);
    axis.position = clamp(axis.position, tile_lo + 0.5, tile_hi - 0.5);
    axis.weight = pairs / footprint;
    return axis;
}

float4 sample_area_linear(float2 position, Bounds bounds, AtlasTile tile, float2 atlas_size) {
    float2 texels = float2(tile.bounds.size) / bounds.size;
    float2 footprint = clamp(texels, 1.0, 3.0);
    float2 tile_lo = float2(tile.bounds.origin);
    float2 tile_hi = tile_lo + float2(tile.bounds.size);
    float2 center = tile_lo + (position - bounds.origin) * texels;
    // A one-texel box inside the tile is exactly a hardware bilinear sample.
    [branch] if (all(abs(texels - 1.0) < 0.00001)
        && all(center - 0.5 >= tile_lo) && all(center + 0.5 <= tile_hi)) {
        return t_sprite.SampleLevel(s_sprite, center / atlas_size, 0);
    }
    // Steady chart textures have exactly two texels per device pixel. Their
    // box filter is four equally weighted bilinear samples; the general
    // pairing is reserved for scaled transitions and partially covered edges.
    float4 sum = float4(0.0, 0.0, 0.0, 0.0);
    [branch] if (all(abs(texels - 2.0) < 0.00001)
        && all(center - 1.0 >= tile_lo) && all(center + 1.0 <= tile_hi)) {
        float2 uv = center / atlas_size;
        float2 half_texel = 0.5 / atlas_size;
        sum = (
            t_sprite.SampleLevel(s_sprite, uv - half_texel, 0)
            + t_sprite.SampleLevel(s_sprite, uv + float2(half_texel.x, -half_texel.y), 0)
            + t_sprite.SampleLevel(s_sprite, uv + float2(-half_texel.x, half_texel.y), 0)
            + t_sprite.SampleLevel(s_sprite, uv + half_texel, 0)
        ) * 0.25;
    } else {
        AreaAxis x = area_axis(center.x, footprint.x, tile_lo.x, tile_hi.x);
        AreaAxis y = area_axis(center.y, footprint.y, tile_lo.y, tile_hi.y);
        float4 top = t_sprite.SampleLevel(s_sprite, float2(x.position.x, y.position.x) / atlas_size, 0) * x.weight.x
                   + t_sprite.SampleLevel(s_sprite, float2(x.position.y, y.position.x) / atlas_size, 0) * x.weight.y;
        float4 bottom = t_sprite.SampleLevel(s_sprite, float2(x.position.x, y.position.y) / atlas_size, 0) * x.weight.x
                      + t_sprite.SampleLevel(s_sprite, float2(x.position.y, y.position.y) / atlas_size, 0) * x.weight.y;
        sum = top * y.weight.x + bottom * y.weight.y;
    }
    return sum;
}

float4 polychrome_sprite_fragment(PolychromeSpriteFragmentInput input): SV_Target {
    PolychromeSprite sprite = poly_sprites[input.sprite_id];
    float4 prefix = float4(0.0, 0.0, 0.0, 0.0);
    if (compose_prefix != 0u) {
        prefix = t_prefix.Load(int3(input.position.xy, 0));
        if (any(input.position.xy < sprite.bounds.origin) || any(input.position.xy >= sprite.bounds.origin + sprite.bounds.size)
            || any(input.position.xy < sprite.content_mask.origin) || any(input.position.xy >= sprite.content_mask.origin + sprite.content_mask.size)) return prefix;
    }
    // Use the same pixel-space mapping for ordinary and background-restoring draws.
    float4 sample;
    if (sprite.pad == SPRITE_AREA_FILTER || sprite.pad == SPRITE_STATIC_AREA_FILTER) {
        sample = sample_area(input.position.xy, sprite.bounds, sprite.tile, false);
    } else if (sprite.pad == SPRITE_PREMULTIPLIED_AREA_FILTER || sprite.pad == SPRITE_IN_SCENE_AREA_FILTER) {
        // Keep the reference sampler out of the optimized draw. FXC flattens
        // a conditional expression here and evaluates both texture paths.
        [branch] if (linear_area_filter != 0u) {
            sample = sample_area_linear(input.position.xy, sprite.bounds, sprite.tile, input.atlas_size);
        } else {
            sample = sample_area(input.position.xy, sprite.bounds, sprite.tile, true);
        }
    } else {
        float2 unit = (input.position.xy - sprite.bounds.origin) / sprite.bounds.size;
        float2 tile_origin = float2(sprite.tile.bounds.origin);
        float2 tile_size = float2(sprite.tile.bounds.size);
        // Linear filtering must stay inside this tile. The atlas sampler's
        // clamp applies to the whole texture, whose adjacent tiles hold other images.
        float2 texel = clamp(tile_origin + unit * tile_size,
                             tile_origin + 0.5, tile_origin + tile_size - 0.5);
        float2 tile_position = texel / input.atlas_size;
        sample = t_sprite.Sample(s_sprite, tile_position);
        sample.rgb *= sample.a;
    }
    float distance = quad_sdf(input.position.xy, sprite.bounds, sprite.corner_radii);

    float4 color = tint_coverage(sample, sprite.coverage_tint);
    if (sprite.grayscale != 0u) {
        float3 grayscale = dot(color.rgb, GRAYSCALE_FACTORS);
        color = float4(grayscale, color.a);
    }
    color *= sprite.opacity * saturate(0.5 - distance);
    if (sprite.coverage_tint != 0u) {
        // Coverage batches use straight-alpha blending: see `over_coverage`.
        float3 ink = coverage_ink(sprite.coverage_tint);
        if (sprite.grayscale != 0u) ink = dot(ink, GRAYSCALE_FACTORS);
        float alpha = coverage_alpha(color.a);
        ink = dithered_ink(ink, alpha, uint(int(input.position.y) + target_origin.y));
        if (compose_prefix != 0u) return over_coverage(ink, alpha, prefix);
        return float4(ink, alpha);
    }
    if (compose_prefix != 0u) {
        // Use the same premultiplied source-over operation as the normal draw.
        precise float4 source = round(saturate(color) * 255.0) / 255.0;
        return source + prefix * (1.0 - source.a);
    }
    return color;
}
