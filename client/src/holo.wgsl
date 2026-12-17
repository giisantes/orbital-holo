// Hologram look: bright at the silhouette (fresnel rim), faint face-on, with
// thin scan lines drifting upwards. Drawn with additive blending, so it glows
// over whatever is behind it.
#import bevy_pbr::{forward_io::VertexOutput, mesh_view_bindings::{view, globals}}

struct Holo {
    color: vec4<f32>,
    // How sharply the glow concentrates at the edges (higher = thinner rim).
    fresnel_power: f32,
    // Scan lines per world unit, and how fast they move.
    scan_density: f32,
    scan_speed: f32,
    // Glow facing the viewer, so the surface isn't invisible in the middle.
    base: f32,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> holo: Holo;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(view.world_position - in.world_position.xyz);
    let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), holo.fresnel_power);
    let wave = 0.5 + 0.5 * sin(in.world_position.y * holo.scan_density - globals.time * holo.scan_speed);
    let scan = smoothstep(0.92, 1.0, wave);
    let intensity = holo.base + rim + scan * (0.05 + 0.4 * rim);
    return vec4<f32>(holo.color.rgb * intensity, 1.0);
}
