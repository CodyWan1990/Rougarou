pub(super) const DOWNSAMPLE_SHADER: &str = r#"#version 100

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
uniform vec2 texel_size;
uniform float offset;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec2 step = texel_size * offset;
    vec4 color = texture2D(tex, v_coords) * 0.5;
    color += texture2D(tex, v_coords + vec2(-step.x, -step.y)) * 0.125;
    color += texture2D(tex, v_coords + vec2( step.x, -step.y)) * 0.125;
    color += texture2D(tex, v_coords + vec2(-step.x,  step.y)) * 0.125;
    color += texture2D(tex, v_coords + vec2( step.x,  step.y)) * 0.125;

#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    color *= alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
"#;

/// Painted behind each workspace card so a desktop with no wallpaper client
/// still shows a card rather than a hole onto the backdrop.
pub(super) const UPSAMPLE_SHADER: &str = r#"#version 100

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
uniform vec2 texel_size;
uniform float offset;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    vec2 step = texel_size * offset;
    vec4 color = texture2D(tex, v_coords + vec2(-step.x, 0.0));
    color += texture2D(tex, v_coords + vec2( step.x, 0.0));
    color += texture2D(tex, v_coords + vec2(0.0, -step.y));
    color += texture2D(tex, v_coords + vec2(0.0,  step.y));
    color += texture2D(tex, v_coords + vec2(-step.x, -step.y)) * 2.0;
    color += texture2D(tex, v_coords + vec2( step.x, -step.y)) * 2.0;
    color += texture2D(tex, v_coords + vec2(-step.x,  step.y)) * 2.0;
    color += texture2D(tex, v_coords + vec2( step.x,  step.y)) * 2.0;
    color /= 12.0;

#if defined(NO_ALPHA)
    color.a = 1.0;
#endif
    color *= alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
"#;

/// Signed distance from a point to a rounded rectangle centred on the origin.
///
/// The window, the focus ring and the shadow all have to trace the *same*
/// curve or they will not line up, so it is written once and spliced into each
/// source by [`with_rounded_box`] - the same shape as Smithay's own
/// `//_DEFINES_` placeholder above.
pub(super) const ROUNDED_BOX: &str = "\
float rounded_box(vec2 point, vec2 half_size, float radius) {
    vec2 q = abs(point) - half_size + radius;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
}
";

/// Splice [`ROUNDED_BOX`] into a shader that asked for it.
pub(super) fn with_rounded_box(source: &str) -> String {
    let spliced = source.replace("//_ROUNDED_BOX_", ROUNDED_BOX);
    debug_assert!(
        spliced.contains("float rounded_box"),
        "placeholder not found"
    );
    spliced
}

pub(super) const WINDOW_SHADER: &str = r#"#version 100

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
// All four are physical pixels. `v_coords` spans 0..1 across this element's
// destination rectangle, so `v_coords * elem_size + geo_offset` lands in
// window-local pixels even when the element is a sub-rectangle of the window.
uniform vec2 elem_size;
uniform vec2 geo_offset;
uniform vec2 geo_size;
uniform float corner_radius;
uniform float opacity;
varying vec2 v_coords;

#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

//_ROUNDED_BOX_

void main() {
    vec4 color = texture2D(tex, v_coords);

#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif

    if (corner_radius > 0.0) {
        vec2 half_size = geo_size * 0.5;
        vec2 point = v_coords * elem_size + geo_offset - half_size;
        float radius = min(corner_radius, min(half_size.x, half_size.y));
        // A pixel of falloff keeps the curve from stair-stepping.
        color *= 1.0 - smoothstep(-1.0, 0.0, rounded_box(point, half_size, radius));
    }

    color *= opacity * alpha;

#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif

    gl_FragColor = color;
}
"#;

/// Drawn over the window's rectangle grown by the ring width, so the outer
/// curve is the window's corner radius plus that width. `size` and `alpha` are
/// supplied by Smithay; `v_coords` spans 0..1 across the area, and `size` is
/// logical, so this works entirely in logical pixels.
pub(super) const RING_SHADER: &str = r#"
precision highp float;

uniform vec2 size;
uniform float alpha;
uniform float corner_radius;
uniform float ring_width;
uniform vec4 ring_color;
varying vec2 v_coords;

//_ROUNDED_BOX_

void main() {
    vec2 half_size = size * 0.5;
    vec2 point = v_coords * size - half_size;

    float outer_radius = min(corner_radius + ring_width, min(half_size.x, half_size.y));
    float outer = rounded_box(point, half_size, outer_radius);

    vec2 inner_half = max(half_size - ring_width, vec2(0.0, 0.0));
    float inner_radius = min(corner_radius, min(inner_half.x, inner_half.y));
    float inner = rounded_box(point, inner_half, inner_radius);

    // Inside the outer curve but outside the inner one: that band is the ring.
    float coverage = (1.0 - smoothstep(-1.0, 0.0, outer)) * smoothstep(-1.0, 0.0, inner);
    gl_FragColor = ring_color * coverage * alpha;
}
"#;

/// Drawn behind a window: the same rounded rectangle, blurred outwards and
/// shifted by the configured offset. The element covers the window grown by
/// `spread` on every side and moved by that offset, so the shadow's own shape
/// sits dead centre and the window it belongs to sits `window_offset` away.
/// Logical pixels throughout, like the ring.
pub(super) const SHADOW_SHADER: &str = r#"
precision highp float;

uniform vec2 size;
uniform float alpha;
uniform float corner_radius;
uniform float spread;
uniform vec4 shadow_color;
uniform vec2 window_offset;
varying vec2 v_coords;

//_ROUNDED_BOX_

void main() {
    vec2 half_size = max(size * 0.5 - spread, vec2(0.0, 0.0));
    float radius = min(corner_radius, min(half_size.x, half_size.y));
    vec2 point = v_coords * size - size * 0.5;

    // Half the falloff falls inside the shape and half outside, which is what
    // makes the edge read as blurred rather than as a bigger rectangle.
    float coverage = 1.0 - smoothstep(-spread, spread, rounded_box(point, half_size, radius));
    // Punch the window back out. Windows are usually translucent here, and a
    // shadow left underneath one would darken the window itself.
    coverage *= smoothstep(-1.0, 0.0, rounded_box(point + window_offset, half_size, radius));

    gl_FragColor = shadow_color * coverage * alpha;
}
"#;

