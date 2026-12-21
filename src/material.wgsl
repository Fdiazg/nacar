// El nácar: interferencia de película fina sobre ruido doblado sobre sí mismo.
// Se antepone CLIP_WGSL de Rune, que aporta `sd_rounded`.

struct U {
    rect: vec4<f32>,    // x, y, ancho, alto en píxeles de ventana
    pass_info: vec4<f32>, // origen del pase, tamaño del pase
    light: vec4<f32>,   // puntero x, y (−0,5..0,5), tiempo, desplazamiento del color
    misc: vec4<f32>,    // radio, 1 si la mezcla es en sRGB
};
@group(0) @binding(0) var<uniform> u: U;

struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    let e = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let p = e * u.rect.zw;
    let q = (u.rect.xy + p - u.pass_info.xy) / u.pass_info.zw;
    return V(vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0), p);
}

fn perm(x: f32) -> f32 { let v = (34.0 * x + 1.0) * x; return v - floor(v / 289.0) * 289.0; }
fn hash(c: vec2<f32>) -> f32 {
    let a = c - floor(c / 289.0) * 289.0;
    return perm(perm(a.x) + a.y) / 288.0;
}
fn noise(a: vec2<f32>) -> f32 {
    let i = floor(a);
    let t = fract(a);
    let f = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    return mix(
        mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x),
        mix(hash(i + vec2(0.0, 1.0)), hash(i + 1.0), f.x),
        f.y,
    );
}
fn layers(p: vec2<f32>) -> f32 {
    var a = p;
    var v = 0.0;
    var w = 0.5;
    for (var i = 0; i < 4; i++) {
        v += w * noise(a);
        a = mat2x2<f32>(1.6, 1.2, -1.2, 1.6) * a + vec2(13.1, 7.7);
        w *= 0.42;
    }
    return v;
}

@fragment
fn fs(v: V) -> @location(0) vec4<f32> {
    let half = u.rect.zw * 0.5;
    let edge = clamp(0.5 - sd_rounded(v.p - half, half, vec4<f32>(u.misc.x)), 0.0, 1.0);
    if (edge <= 0.0) { discard; }

    let t = u.light.z;
    let a = vec2(v.p.x, u.rect.w - v.p.y) / u.rect.w * 1.5;
    let q = vec2(layers(a + t * 0.04), layers(a + vec2(5.2, 1.3) - t * 0.03));
    let b = a * 1.1 + q * 1.7;
    let z = vec2(layers(b + vec2(1.7, 9.2) + u.light.xy * 0.3), layers(b + vec2(8.3, 2.8)));
    let f = layers(a + z * 1.7);

    let e = f * 3.1 + z.x * 1.5 + u.light.w;
    let c = 0.5 + 0.5 * cos(6.2831853 * (e * vec3(1.0, 0.93, 0.84) + vec3(0.0, 0.36, 0.58)));
    let vein = sin(f * 88.0 + z.y * 26.0) * 0.5 + 0.5;
    let rim = pow(smoothstep(0.28, 0.78, z.y), 1.4);
    var col = mix(vec3(0.01, 0.06, 0.08), c * vec3(0.56, 0.84, 0.9) + vec3(0.02, 0.05, 0.1), 0.22 + rim * 0.78);
    col *= 0.72 + vein * 0.3;
    col += pow(rim * c.g, 3.0) * vec3(0.35, 0.5, 0.45);
    col = clamp(col, vec3(0.0), vec3(1.0));
    // El color se pensó en sRGB; un destino lineal lo recibe decodificado.
    if (u.misc.y < 0.5) { col = pow(col, vec3(2.2)); }
    return vec4(col * edge, edge);
}
