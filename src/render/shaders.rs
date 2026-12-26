/// Signed distance from a point to a rounded rectangle centred on the origin.
/// Shared by window corners, focus rings, and shadows so their curves line up.
pub(super) const ROUNDED_BOX: &str = "\
float rounded_box(vec2 point, vec2 half_size, float radius) {
    vec2 q = abs(point) - half_size + radius;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
}
";

fn tex_shader(uniforms: &str, rounded: bool, body: &str) -> String {
    let helpers = if rounded { ROUNDED_BOX } else { "" };
    format!(
        r#"#version 100

//_DEFINES_

#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif

precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif

uniform float alpha;
{uniforms}
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

{helpers}
void main() {{
{body}
#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}}
"#
    )
}

fn pixel_shader(uniforms: &str, body: &str) -> String {
    format!(
        r#"
precision highp float;

uniform vec2 size;
uniform float alpha;
{uniforms}
varying vec2 v_coords;

{ROUNDED_BOX}
void main() {{
{body}
}}
"#
    )
}

pub(super) fn downsample_shader() -> String {
    tex_shader(
        "uniform vec2 texel_size;\nuniform float offset;\nuniform vec2 uv_max;",
        false,
        r#"    vec2 step = texel_size * offset;
    vec4 color = texture2D(tex, clamp(v_coords, vec2(0.0), uv_max)) * 0.5;
    color += texture2D(tex, clamp(v_coords + vec2(-step.x, -step.y), vec2(0.0), uv_max)) * 0.125;
    color += texture2D(tex, clamp(v_coords + vec2( step.x, -step.y), vec2(0.0), uv_max)) * 0.125;
    color += texture2D(tex, clamp(v_coords + vec2(-step.x,  step.y), vec2(0.0), uv_max)) * 0.125;
    color += texture2D(tex, clamp(v_coords + vec2( step.x,  step.y), vec2(0.0), uv_max)) * 0.125;
#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    color *= alpha;"#,
    )
}

pub(super) fn upsample_shader() -> String {
    tex_shader(
        "uniform vec2 texel_size;\nuniform float offset;\nuniform vec2 uv_max;",
        false,
        r#"    vec2 step = texel_size * offset;
    vec4 color = texture2D(tex, clamp(v_coords + vec2(-step.x, 0.0), vec2(0.0), uv_max));
    color += texture2D(tex, clamp(v_coords + vec2( step.x, 0.0), vec2(0.0), uv_max));
    color += texture2D(tex, clamp(v_coords + vec2(0.0, -step.y), vec2(0.0), uv_max));
    color += texture2D(tex, clamp(v_coords + vec2(0.0,  step.y), vec2(0.0), uv_max));
    color += texture2D(tex, clamp(v_coords + vec2(-step.x, -step.y), vec2(0.0), uv_max)) * 2.0;
    color += texture2D(tex, clamp(v_coords + vec2( step.x, -step.y), vec2(0.0), uv_max)) * 2.0;
    color += texture2D(tex, clamp(v_coords + vec2(-step.x,  step.y), vec2(0.0), uv_max)) * 2.0;
    color += texture2D(tex, clamp(v_coords + vec2( step.x,  step.y), vec2(0.0), uv_max)) * 2.0;
    color /= 12.0;
#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    color *= alpha;"#,
    )
}

/// `elem_size`, `geo_offset` and `geo_size` are physical pixels, so
/// `v_coords * elem_size + geo_offset` is window-local even when the element is
/// a sub-rectangle of the window.
pub(super) fn window_shader() -> String {
    tex_shader(
        "uniform vec2 elem_size;\nuniform vec2 geo_offset;\nuniform vec2 geo_size;\nuniform float corner_radius;\nuniform float opacity;",
        true,
        r#"    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    if (corner_radius > 0.0) {
        vec2 half_size = geo_size * 0.5;
        vec2 point = v_coords * elem_size + geo_offset - half_size;
        float radius = min(corner_radius, min(half_size.x, half_size.y));
        color *= 1.0 - smoothstep(-1.0, 0.0, rounded_box(point, half_size, radius));
    }
    color *= opacity * alpha;"#,
    )
}

/// Covers the window grown by the ring width, in logical pixels.
pub(super) fn ring_shader() -> String {
    pixel_shader(
        "uniform float corner_radius;\nuniform float ring_width;\nuniform vec4 ring_color;",
        r#"    vec2 half_size = size * 0.5;
    vec2 point = v_coords * size - half_size;
    float outer_radius = min(corner_radius + ring_width, min(half_size.x, half_size.y));
    float outer = rounded_box(point, half_size, outer_radius);
    vec2 inner_half = max(half_size - ring_width, vec2(0.0, 0.0));
    float inner_radius = min(corner_radius, min(inner_half.x, inner_half.y));
    float inner = rounded_box(point, inner_half, inner_radius);
    float coverage = (1.0 - smoothstep(-1.0, 0.0, outer)) * smoothstep(-1.0, 0.0, inner);
    gl_FragColor = ring_color * coverage * alpha;"#,
    )
}

/// Covers the window grown by `spread` and moved by the offset, in logical
/// pixels. The window is punched back out: windows are often translucent, and a
/// shadow left underneath would darken them.
pub(super) fn shadow_shader() -> String {
    pixel_shader(
        "uniform float corner_radius;\nuniform float spread;\nuniform vec4 shadow_color;\nuniform vec2 window_offset;",
        r#"    vec2 half_size = max(size * 0.5 - spread, vec2(0.0, 0.0));
    float radius = min(corner_radius, min(half_size.x, half_size.y));
    vec2 point = v_coords * size - size * 0.5;
    float coverage = 1.0 - smoothstep(-spread, spread, rounded_box(point, half_size, radius));
    coverage *= smoothstep(-1.0, 0.0, rounded_box(point + window_offset, half_size, radius));
    gl_FragColor = shadow_color * coverage * alpha;"#,
    )
}
