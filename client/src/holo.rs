//! The hologram material (see `holo.wgsl`), used for the globe's glow and
//! the satellite models. The shader is embedded in the binary, so the web
//! build needs no extra files.

use bevy::{
    asset::embedded_asset, prelude::*, reflect::TypePath, mesh::MeshVertexBufferLayoutRef,
    pbr::{MaterialPipeline, MaterialPipelineKey},
    render::render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError},
    shader::ShaderRef,
};

pub struct HoloPlugin;

impl Plugin for HoloPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "holo.wgsl");
        app.add_plugins(MaterialPlugin::<HoloMaterial>::default());
    }
}

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct HoloParams {
    pub color: Vec4,
    pub fresnel_power: f32,
    pub scan_density: f32,
    pub scan_speed: f32,
    pub base: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct HoloMaterial {
    #[uniform(0)]
    pub params: HoloParams,
}

impl HoloMaterial {
    /// Cyan hologram. `brightness` scales the colour (values above 1 bloom).
    pub fn cyan(brightness: f32, fresnel_power: f32, scan_density: f32, base: f32) -> Self {
        Self {
            params: HoloParams {
                color: Vec4::new(0.0, 0.9 * brightness, 1.1 * brightness, 1.0),
                fresnel_power,
                scan_density,
                scan_speed: 1.5,
                base,
            },
        }
    }
}

impl Material for HoloMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://orbital_holo/holo.wgsl".into()
    }

    // Additive: glows over what's behind it and never darkens it.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }

    // A glow must never hide what's behind it (the coastlines sit just under
    // the globe's shell), so it doesn't write depth.
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}
