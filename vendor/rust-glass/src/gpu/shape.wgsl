// Everything that is not glass: fills, strokes, shadows, text, icons, images.

struct Shape {
    rect: vec4f,
    uv: vec4f,          // texture coords, or gradient direction in xy
    color: vec4f,
    color2: vec4f,
    radius: vec2f,
    stroke: f32,
    soft: f32,
    clip: vec4f,
    kind: u32,
    mask: u32,
    power: f32,
    pad: f32,
};

@group(0) @binding(3) var<storage, read> shapes: array<Shape>;
@group(1) @binding(0) var glyphs: texture_2d<f32>;
@group(1) @binding(1) var sprites: texture_2d<f32>;
@group(2) @binding(0) var image: texture_2d<f32>;

const RRECT: u32 = 0u;
const GLYPH: u32 = 1u;
const SPRITE: u32 = 2u;
const IMAGE: u32 = 3u;
const ARC: u32 = 4u;
const LINE: u32 = 5u;
// The inside of glass drawn at half resolution: premultiplied, scaled up.
const HALF: u32 = 6u;
const NV12: u32 = 7u;
const WAVES: u32 = 8u;
// Letters that sway like jelly, and the color that runs out from behind them.
const JELLY: u32 = 20u;
const GOO: u32 = 21u;

// Same palette and resting curves as the software wallpaper. Only the
// wave geometry and the position of the highlights change over time.
fn waves(uv: vec2f, dark: f32, m: vec4f, pixel: vec2f) -> vec3f {
    let a = mix(vec3f(228,246,255), vec3f(11,22,51), dark);
    let b = mix(vec3f(202,192,255), vec3f(33,24,88), dark);
    let c = mix(vec3f(100,155,255), vec3f(24,77,157), dark);
    let d = mix(vec3f(236,255,255), vec3f(113,217,255), dark);
    let e = mix(vec3f(131,117,248), vec3f(117,93,250), dark);
    let f = mix(vec3f(190,234,255), vec3f(8,15,40), dark);
    let x = uv.x - 0.5;
    let t = vec4f(0,1,2,3);
    let glow = (uv - vec2f(0.12 + 0.065*m.y, 0.52 + 0.045*m.w)) * vec2f(3., 2.44949);
    var col = mix(mix(a, b, dot(uv,vec2f(0.68,0.32))), c, exp(-dot(glow,glow))*0.9);
    let bend = sin(x*4.6 + t*1.6 + m*0.25);
    let v = uv.y - (0.34 + 0.15*t + bend*(0.13 + 0.012*m.wxyz)
        - x*(0.16 + t*0.04) + 0.013*m.zwxy);
    let light = 0.5 + 0.5*cos(x*6.0 + t*2.0 + m.yzwx*0.56);
    let shine = light*light;
    let edge = array<vec3f,4>(d,d,e,d);
    let base = array<vec3f,4>(c,e,f,c);
    let rim = exp(-abs(v)*45.) * (0.08 + 0.32*shine);
    let silk = exp(-max(v,vec4f(0.))*9.) * (0.12 + 0.5*shine);
    let cover = clamp(v*G.size.y + 0.5, vec4f(0.), vec4f(1.)) * (0.26 + 0.15*t);
    for (var i = 0; i < 4; i++) {
        col = mix(col, mix(base[i], edge[i], silk[i]), cover[i]);
        col = mix(col, edge[i], rim[i]);
    }
    // Screen-space dither keeps long gradients smooth without temporal noise.
    let noise = fract(52.982 * fract(dot(pixel, vec2f(0.06711056, 0.00583715)))) - 0.5;
    return (col + noise) / 255.;
}

// Four lights over black that wander about. Their edges bend like a liquid, and between them the
// black stays.
// Two values that `both` in `paint.rs` put into one number.
fn apart(x: f32) -> vec2f {
    let a = floor(x / 4096.);
    return vec2f(a, x - a * 4096.) / 4095.;
}

fn liquid(p: vec2f, s: Shape) -> vec4f {
    let size = max(s.rect.zw - s.rect.xy, vec2f(1.));
    let uv = (p - s.rect.xy) / size;
    let t = s.soft;
    let beating = apart(s.color2.a);
    let opening = apart(s.uv.w);
    let beat = beating.x;
    let open = opening.x;
    let red = apart(s.radius.x);
    let green = apart(s.radius.y);
    let blue = apart(s.stroke);
    let spreading = apart(s.power);
    let tilt = vec2f(red.y, green.y) * 2. - 1.;
    let places = u32(s.pad);
    let push = vec2f(f32((places >> 2u) & 1023u), f32(places >> 12u)) / 1023.;
    // Bent twice, the second time finer. Not so far that a light would fold over itself.
    var q = uv * vec2f(clamp(size.x / size.y, 0.6, 2.2), 1.);
    var bend = 0.075 * vec2f(sin(q.y * 4.3 + t * 0.23 + 1.7), cos(q.x * 3.7 - t * 0.19 + 2.9));
    q += bend * 2.;
    bend += 0.035 * vec2f(sin(q.y * 7.9 - t * 0.27 + 0.6), cos(q.x * 7.1 + t * 0.31 + 4.4));
    var at = uv + bend;
    // The lights give way to a finger, and a touch sends a ring through them.
    let shape = vec2f(size.x / size.y, 1.) / max(1., size.x / size.y);
    let away = (uv - push) * shape;
    let near = exp(-dot(away, away) / 0.055) * beating.y;
    at -= away * near * 0.95;
    let ringed = (uv - vec2f(blue.y, spreading.y)) * shape;
    let far = length(ringed);
    let fading = (1. - opening.y) * (1. - opening.y);
    let ring = exp(-pow((far - opening.y * 1.15) / (0.06 + 0.10 * opening.y), 2.)) * fading;
    at -= ringed / max(far, 0.02) * ring * 0.075;
    let colors = array<vec3f, 4>(s.color.rgb, s.color2.rgb, s.uv.xyz, vec3f(red.x, green.x, blue.x));
    // Where each light is, how far it goes, how fast, and how large it is.
    let mid = array<vec2f, 4>(vec2f(0.72, 0.30), vec2f(0.22, 0.78), vec2f(0.60, 0.92), vec2f(0.12, 0.12));
    let way = array<vec2f, 4>(vec2f(0.20, 0.22), vec2f(0.18, 0.18), vec2f(0.28, 0.14), vec2f(0.16, 0.20));
    let pace = array<vec2f, 4>(vec2f(0.23, 0.17), vec2f(0.16, 0.21), vec2f(0.19, 0.13), vec2f(0.12, 0.18));
    let large = vec4f(1.05, 0.95, 0.80, 0.75);
    let swell = vec4f(0.15, 0.11, 0.08, 0.08);
    // Rounder than the page, but still as wide as it is on a wide window.
    let side = size * 0.8 + size.yx * 0.2;
    var c = s.color.rgb * 0.08;
    for (var i = 3; i >= 0; i--) {
        let phase = f32(i) * 1.9;
        // The near ones move further when the device is tilted.
        let o = mid[i] + tilt * (0.10 - 0.022 * f32(i)) + way[i] * vec2f(sin(t * pace[i].x + phase), cos(t * pace[i].y + phase * 1.3));
        let reach = side * 0.5 * large[i] * (1. + 0.1 * sin(t * 0.21 + phase))
            * (1. + 0.20 * open) * (1. + beat * swell[i] * (1. + 0.9 * open));
        let r = clamp(1. - length((at - o) * size / reach), 0., 1.);
        c = mix(c, mix(colors[i], vec3f(1.), beat * 0.07), r * r * (3. - 2. * r) * (0.90 + beat * (0.08 + 0.02 * open)));
    }
    c *= 1. + 0.16 * near + 0.55 * ring;
    // Words start on the left, so it stays calmer there.
    c *= mix(mix(0.66, 0.88, open), 0.94, uv.x);
    // New colors run in from a corner like ink. The front carries the strongest of them, or black
    // would come first where no light is.
    var cover = 1.;
    if (spreading.x < 1.) {
        let corner = abs(at - vec2f(f32(places & 1u), f32((places >> 1u) & 1u)));
        let front = spreading.x * 1.75 - length(corner) / 1.4142;
        cover = smoothstep(0., 0.45, front);
        let crest = smoothstep(0.05, 0.35, front) * (1. - smoothstep(0.35, 0.80, front));
        c = mix(c, s.color.rgb, crest * 0.60 * (1. - spreading.x * spreading.x));
    }
    return vec4f(clamp(c, vec3f(0.), vec3f(1.)), 1.) * cover;
}

// The lights are soft, so they are worked out at the corners of a mesh and run evenly in between.
// For every pixel it would be the most expensive thing on the screen. Rows of one strip, as in
// `LIQUID_VERTICES`.
const MESH: vec2u = vec2u(20u, 36u);
fn mesh_corner(vi: u32) -> vec2f {
    let row = 2u * MESH.x + 4u;
    let k = clamp(vi % row, 1u, row - 2u) - 1u;
    return vec2f(f32(k >> 1u), f32(vi / row + (k & 1u))) / vec2f(MESH);
}

struct VOut {
    @builtin(position) pos: vec4f,
    @location(0) p: vec2f,
    @location(1) t: vec2f,
    @location(2) @interpolate(flat) i: u32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let s = shapes[ii];
    let c = quad_corner(vi);
    var lo = s.rect.xy;
    var hi = s.rect.zw;
    if (s.kind == LINE) {
        let r = s.stroke + 1.0;
        lo = min(s.rect.xy, s.rect.zw) - r;
        hi = max(s.rect.xy, s.rect.zw) + r;
    } else if (s.kind == RRECT || s.kind == ARC) {
        let e = s.soft * 2.5 + 1.0;
        lo -= e;
        hi += e;
    }
    if (s.kind >= JELLY) {
        let e = s.soft + s.stroke + 1.0;
        lo -= e;
        hi += e;
    }
    var o: VOut;
    o.p = mix(lo, hi, c);
    o.t = mix(s.uv.xy, s.uv.zw, c);
    o.pos = to_ndc(o.p);
    o.i = ii;
    return o;
}

// Color of a picture that shows `span` of itself on an area of twice `half`.
fn picture(at: vec2f, span: vec2f, half: vec2f) -> vec4f {
    let texels = abs(span) * vec2f(textureDimensions(image));
    let ratio = texels / max(half * 2.0, vec2f(1.0));
    let lod = max(log2(max(max(ratio.x, ratio.y), 0.001)), 0.0);
    var t = textureSampleLevel(image, samp, at, 0.0);
    if (lod > 0.0) {
        // The mipmap closest in size is a blurred one. Four samples of a finer one, spread
        // over the pixel, keep more detail and flicker less while the image moves.
        let fine = max(lod - 1.25, 0.0);
        let q = span / max(half * 2.0, vec2f(1.0)) * 0.2 * min(lod, 1.0);
        let r = vec2f(q.x, -q.y);
        t = (textureSampleLevel(image, samp, at + q, fine) + textureSampleLevel(image, samp, at - q, fine)
            + textureSampleLevel(image, samp, at + r, fine) + textureSampleLevel(image, samp, at - r, fine)) * 0.25;
    }
    return t;
}

fn finish(i: u32, p: vec2f, color: vec4f, cov: f32) -> vec4f {
    let a = color.a * cov * clip_coverage(shapes[i].clip, p) * mask_coverage(shapes[i].mask, p);
    return vec4f(color.rgb * a, a);
}

// Coverage of the letter of a shape at a place that may lie beside it.
fn letter(i: u32, p: vec2f) -> f32 {
    let r = shapes[i].rect;
    let at = (p - r.xy) / (r.zw - r.xy);
    let inside = all(at >= vec2f(0.0)) && all(at <= vec2f(1.0));
    let t = shapes[i].uv;
    return select(0.0, textureSampleLevel(glyphs, samp, mix(t.xy, t.zw, at), 0.0).r, inside);
}
// One wave runs through all letters of a word, as it is told by the place on the screen.
fn sway(i: u32, p: vec2f) -> vec2f {
    let q = p / shapes[i].pad;
    let t = shapes[i].power;
    return p + shapes[i].soft * vec2f(0.55 * sin(q.y * 5.2 + t), 0.85 * sin(q.x * 4.2 - t * 1.15));
}
// The blurred letter with a hard edge again, so what comes close flows together. It is pulled down
// in a few places, which makes drops.
fn goo(i: u32, p: vec2f) -> f32 {
    let q = p.x / shapes[i].pad;
    let t = shapes[i].power;
    let at = sway(i, p);
    let tongue = smoothstep(0.35, 1.0, 0.5 + 0.5 * sin(q * 4.1 + t * 0.22 + 1.9 * sin(q * 1.7 - t * 0.13)));
    let far = shapes[i].stroke * tongue;
    var v = letter(i, at);
    for (var k = 1; k <= 5; k++) {
        v = max(v, letter(i, at - vec2f(0.0, far * f32(k) * 0.2)) * (1.0 - 0.035 * f32(k)));
    }
    return smoothstep(0.36, 0.50, v);
}

// Rounded rectangles, text and pictures: nearly all there is.
fn usual(i: u32, in: VOut, p: vec2f) -> vec4f {
    var cov = 1.0;
    var color = shapes[i].color;
    let center = (shapes[i].rect.xy + shapes[i].rect.zw) * 0.5;
    let half = (shapes[i].rect.zw - shapes[i].rect.xy) * 0.5;

    if (shapes[i].kind == GOO) {
        cov = goo(i, p);
    } else if (shapes[i].kind == GLYPH || shapes[i].kind == JELLY) {
        if (shapes[i].kind == GLYPH) {
            cov = textureSampleLevel(glyphs, samp, in.t, 0.0).r;
        } else {
            cov = letter(i, sway(i, p));
        }
        if (shapes[i].radius.y > 0.0) {
            let edge = shapes[i].radius.x;
            let amount = smoothstep(edge - shapes[i].radius.y, edge + shapes[i].radius.y, p.x);
            color = mix(shapes[i].color2, shapes[i].color, amount);
        }
    } else if (shapes[i].kind == SPRITE) {
        let t = textureSampleLevel(sprites, samp, in.t, 0.0);
        color = vec4f(t.rgb / max(t.a, 1e-4), t.a * shapes[i].color.a);
    } else {
        let d = sd_squircle(p - center, half, shapes[i].radius, shapes[i].power).x;
        if (shapes[i].stroke > 0.0) {
            cov = edge_aa(abs(d + shapes[i].stroke * 0.5) - shapes[i].stroke * 0.5);
        } else if (shapes[i].soft > 0.0) {
            cov = 1.0 / (1.0 + exp(d / (shapes[i].soft * 0.42)));
        } else {
            cov = edge_aa(d);
        }
        if (shapes[i].kind == IMAGE) {
            let t = picture(in.t, shapes[i].uv.zw - shapes[i].uv.xy, half);
            color = vec4f(t.rgb * shapes[i].color.rgb, t.a * shapes[i].color.a);
        } else {
            let t = clamp(dot((p - shapes[i].rect.xy) / max(half * 2.0, vec2f(1.0)), shapes[i].uv.xy), 0.0, 1.0);
            color = mix(shapes[i].color, shapes[i].color2, t);
        }
    }

    return finish(i, p, color, cov);
}

// A program is as slow as the most demanding thing it can do, whether it does it or not, on the
// graphics chips of telephones above all. So there is one for each of these, chosen by `Look` in
// the renderer.
@fragment
fn fs_light(in: VOut) -> @location(0) vec4f {
    return usual(in.i, in, in.p);
}

// Rectangles and their shadows. They cover more than all the rest, so nothing is read for a pixel:
// what is the same all over comes from the corners.
struct BoxOut {
    @builtin(position) pos: vec4f,
    // From the middle, and how far along the gradient.
    @location(0) q: vec3f,
    // Half the size, and the radius of the corners.
    @location(1) @interpolate(flat) size: vec4f,
    // Power of the corners, stroke, softness.
    @location(2) @interpolate(flat) edge: vec3f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) color2: vec4f,
};
@vertex
fn vs_box(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> BoxOut {
    let s = shapes[ii];
    let e = s.soft * 2.5 + 1.;
    let p = clamp(mix(s.rect.xy - e, s.rect.zw + e, quad_corner(vi)), s.clip.xy, max(s.clip.zw, s.clip.xy));
    let half = (s.rect.zw - s.rect.xy) * 0.5;
    var o: BoxOut;
    o.pos = to_ndc(p);
    o.q = vec3f(p - (s.rect.xy + s.rect.zw) * 0.5, dot((p - s.rect.xy) / max(half * 2., vec2f(1.)), s.uv.xy));
    o.size = vec4f(half, s.radius);
    o.edge = vec3f(s.power, s.stroke, s.soft);
    o.color = s.color;
    o.color2 = s.color2;
    return o;
}
@fragment
fn fs_box(in: BoxOut) -> @location(0) vec4f {
    let d = sd_squircle(in.q.xy, in.size.xy, in.size.zw, in.edge.x).x;
    var cov: f32;
    if (in.edge.y > 0.) {
        cov = edge_aa(abs(d + in.edge.y * 0.5) - in.edge.y * 0.5);
    } else if (in.edge.z > 0.) {
        cov = 1. / (1. + exp(d / (in.edge.z * 0.42)));
    } else {
        cov = edge_aa(d);
    }
    let color = mix(in.color, in.color2, clamp(in.q.z, 0., 1.));
    let a = color.a * cov;
    return vec4f(color.rgb * a, a);
}

// Covers.
struct PictureOut {
    @builtin(position) pos: vec4f,
    @location(0) q: vec4f,
    @location(1) @interpolate(flat) size: vec4f,
    // Power of the corners, and how much of the picture is shown.
    @location(2) @interpolate(flat) edge: vec3f,
    @location(3) @interpolate(flat) color: vec4f,
};
@vertex
fn vs_picture(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> PictureOut {
    let s = shapes[ii];
    let p = clamp(mix(s.rect.xy, s.rect.zw, quad_corner(vi)), s.clip.xy, max(s.clip.zw, s.clip.xy));
    let size = max(s.rect.zw - s.rect.xy, vec2f(1e-3));
    let span = s.uv.zw - s.uv.xy;
    var o: PictureOut;
    o.pos = to_ndc(p);
    o.q = vec4f(p - (s.rect.xy + s.rect.zw) * 0.5, s.uv.xy + span * (p - s.rect.xy) / size);
    o.size = vec4f(size * 0.5, s.radius);
    o.edge = vec3f(s.power, span);
    o.color = s.color;
    return o;
}
@fragment
fn fs_picture(in: PictureOut) -> @location(0) vec4f {
    let t = picture(in.q.zw, in.edge.yz, in.size.xy);
    let a = t.a * in.color.a * edge_aa(sd_squircle(in.q.xy, in.size.xy, in.size.zw, in.edge.x).x);
    return vec4f(t.rgb * in.color.rgb * a, a);
}

// Large plain areas and even gradients. Everything about them is settled at the corners.
struct FlatOut {
    @builtin(position) pos: vec4f,
    @location(0) color: vec4f,
};
@vertex
fn vs_even(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> FlatOut {
    let s = shapes[ii];
    let p = mix(max(s.rect.xy, s.clip.xy), min(s.rect.zw, s.clip.zw), quad_corner(vi));
    let t = clamp(dot((p - s.rect.xy) / max(s.rect.zw - s.rect.xy, vec2f(1.)), s.uv.xy), 0., 1.);
    let c = mix(s.color, s.color2, t);
    return FlatOut(to_ndc(p), vec4f(c.rgb * c.a, c.a));
}
@fragment
fn fs_even(in: FlatOut) -> @location(0) vec4f {
    return in.color;
}

struct LiquidOut {
    @builtin(position) pos: vec4f,
    @location(0) lit: vec4f,
    @location(1) p: vec2f,
    @location(2) @interpolate(flat) i: u32,
};
@vertex
fn vs_liquid(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> LiquidOut {
    let s = shapes[ii];
    let p = mix(s.rect.xy, s.rect.zw, mesh_corner(vi));
    return LiquidOut(to_ndc(p), liquid(p, s) * s.color.a, p, ii);
}
@fragment
fn fs_liquid(in: LiquidOut) -> @location(0) vec4f {
    let noise = fract(52.982 * fract(dot(in.p, vec2f(0.06711056, 0.00583715)))) - 0.5;
    let lit = vec4f(max(in.lit.rgb + noise / 255. * in.lit.a, vec3f(0.)), in.lit.a);
    return lit * clip_coverage(shapes[in.i].clip, in.p) * mask_coverage(shapes[in.i].mask, in.p);
}

// What is seldom there: arcs, lines, video, insides of glass and the drawn wallpaper.
@fragment
fn fs(in: VOut) -> @location(0) vec4f {
    let s = shapes[in.i];
    let p = in.p;
    let center = (s.rect.xy + s.rect.zw) * 0.5;
    let half = (s.rect.zw - s.rect.xy) * 0.5;
    var cov = 1.0;
    var color = s.color;
    if (s.kind == WAVES) {
        let rgb = waves(in.t, s.color.r, s.color2, p);
        return vec4f(rgb, 1.) * s.color.a * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == NV12) {
        // The aligned Y plane is followed by interleaved CbCr at half resolution.
        // Clamp to visible texel centres so the driver padding cannot bleed in.
        let dims = textureDimensions(image);
        let xy = clamp(in.t, vec2f(0.5), s.uv.zw - 0.5);
        // Full-range BT.709, matching the native video processor.
        let y = textureSampleLevel(image, samp, xy / vec2f(dims), 0.0).r;
        let uv = vec2i(i32(xy.x * 0.5)*2, i32(dims.y / 3u * 2u) + i32(xy.y * 0.5));
        let u = textureLoad(image, uv, 0).r - 128.0/255.0;
        let v = textureLoad(image, uv + vec2i(1,0), 0).r - 128.0/255.0;
        let rgb = clamp(vec3f(y + 1.5748*v, y - 0.187324*u - 0.468124*v, y + 1.8556*u), vec3f(0.), vec3f(1.));
        return vec4f(rgb, 1.) * s.color.a * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == HALF) {
        let t = textureSampleLevel(image, samp, in.t, 0.0);
        return t * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == LINE) {
        let a = s.rect.xy;
        let ab = s.rect.zw - a;
        let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-5), 0.0, 1.0);
        let d = length(p - a - ab * h) - s.stroke;
        cov = edge_aa(d);
    } else if (s.kind == ARC) {
        // radius.x = start angle, radius.y = sweep, round caps
        let q = p - center;
        let rr = min(half.x, half.y) - s.stroke;
        var ang = atan2(q.y, q.x) - s.radius.x;
        ang = ang - floor(ang / 6.2831853) * 6.2831853;
        var d: f32;
        if (ang <= s.radius.y) {
            d = abs(length(q) - rr) - s.stroke;
        } else {
            let e0 = vec2f(cos(s.radius.x), sin(s.radius.x)) * rr;
            let e = s.radius.x + s.radius.y;
            let e1 = vec2f(cos(e), sin(e)) * rr;
            d = min(length(q - e0), length(q - e1)) - s.stroke;
        }
        cov = edge_aa(d);
        // The round cap before the start keeps the start color.
        var at = clamp(ang / max(s.radius.y, 1e-3), 0.0, 1.0);
        if (ang > s.radius.y && 6.2831853 - ang < ang - s.radius.y) {
            at = 0.0;
        }
        color = mix(s.color, s.color2, at);
    } else {
        return usual(in.i, in, p);
    }
    return finish(in.i, p, color, cov);
}
