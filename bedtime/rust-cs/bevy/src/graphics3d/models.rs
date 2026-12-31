use super::Graphics3dAssets;
use crate::{DynamicBuilder, ScriptAssets, graphics::Color};
use bevy::prelude::{
    AssetServer, Cuboid, Image, Mesh, Mesh3d as NativeMesh, MeshMaterial3d, Meshable, Plane3d,
    Sphere, StandardMaterial, WorldAsset, WorldAssetRoot,
};
use rust_cs::{AssetId, CSharpPod, Error};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct ModelInstance {
    pub source: AssetId,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Mesh3d {
    pub source: AssetId,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct Material3d {
    pub source: AssetId,
}

pub(super) fn register(
    builder: &mut DynamicBuilder,
    server: &AssetServer,
    images: ScriptAssets<Image>,
) -> Result<Graphics3dAssets, Error> {
    let models = builder.register_labeled_loader::<WorldAsset>(server, "model", Some("Scene0"))?;
    let check = models.clone();
    builder
        .host
        .register_function("is_model", move |id: AssetId| check.resolve(id).is_some())?;
    let read = models.clone();
    let create = models.clone();
    builder.register_readonly_with_constructor::<WorldAssetRoot, ModelInstance>(
        move |root| ModelInstance {
            source: read.key_for(&root.0).unwrap_or_default(),
        },
        move |view| create.resolve(view.source).map(WorldAssetRoot),
    )?;

    let meshes = builder.register_controlled_assets::<Mesh>(server, "mesh")?;
    let read = meshes.clone();
    let write = meshes.clone();
    let create = meshes.clone();
    builder.register_component_adapter_with_constructor::<NativeMesh, Mesh3d>(
        move |mesh| Mesh3d {
            source: read.key_for(&mesh.0).unwrap_or_default(),
        },
        move |mesh, view| {
            if let Some(handle) = write.resolve(view.source) {
                mesh.0 = handle;
            }
        },
        move |view| NativeMesh(create.resolve(view.source).unwrap_or_default()),
    )?;
    let cache = meshes.clone();
    let generator = server.clone();
    builder
        .host
        .register_function("create_mesh", move |kind: i32, x: f32, y: f32, z: f32| {
            if !(0..=2).contains(&kind) || [x, y, z].iter().any(|v| !v.is_finite() || *v <= 0.) {
                return AssetId::default();
            }
            cache.generated(&generator, format!("{kind}/{x}/{y}/{z}"), || match kind {
                0 => Cuboid::new(x, y, z).into(),
                1 => Sphere::new(x).into(),
                _ => Plane3d::default().mesh().size(x, z).into(),
            })
        })?;

    let materials = builder.register_controlled_assets::<StandardMaterial>(server, "material")?;
    let read = materials.clone();
    let write = materials.clone();
    let create = materials.clone();
    builder.register_component_adapter_with_constructor::<MeshMaterial3d<StandardMaterial>, Material3d>(
        move |material| Material3d { source: read.key_for(&material.0).unwrap_or_default() },
        move |material, view| {
            if let Some(handle) = write.resolve(view.source) {
                material.0 = handle;
            }
        },
        move |view| MeshMaterial3d(create.resolve(view.source).unwrap_or_default()),
    )?;
    let cache = materials.clone();
    let textures = images.clone();
    let generator = server.clone();
    builder.host.register_function(
        "create_material",
        move |tint: Color, roughness: f32, metallic: f32, texture: AssetId| {
            let image = textures.resolve(texture);
            if texture != AssetId::default() && image.is_none() {
                return AssetId::default();
            }
            let key = format!(
                "{}/{}/{}/{}/{roughness}/{metallic}/{:?}",
                tint.r,
                tint.g,
                tint.b,
                tint.a,
                image.as_ref().map(|h| h.id())
            );
            cache.generated(&generator, key, || StandardMaterial {
                base_color: tint.into(),
                base_color_texture: image,
                perceptual_roughness: roughness,
                metallic,
                ..Default::default()
            })
        },
    )?;
    builder.host.add_binding_source(include_str!("Models.cs"));
    Ok(Graphics3dAssets {
        images,
        models,
        meshes,
        materials,
    })
}
