//! Opt-in 2D bindings. All entity data stays in the native Bevy components.
use crate::{DynamicBuilder, ScriptAssets};
use bevy::prelude::{
    AssetServer, Camera as NativeCamera, Camera2d as NativeCamera2d, Color as NativeColor,
    GlobalTransform as NativeGlobal, Image, Rect, Sprite as NativeSprite, Vec2,
    Visibility as NativeVisibility,
};
use rust_cs::{AssetId, CSharpPod, Error, PodBool};

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
pub(crate) struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl From<NativeColor> for Color {
    fn from(color: NativeColor) -> Self {
        let c = color.to_srgba();
        Self {
            r: c.red,
            g: c.green,
            b: c.blue,
            a: c.alpha,
        }
    }
}

impl From<Color> for NativeColor {
    fn from(c: Color) -> Self {
        Self::srgba(c.r, c.g, c.b, c.a)
    }
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct SpriteRegion {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct Sprite {
    pub image: AssetId,
    pub tint: Color,
    pub region: SpriteRegion,
    pub width: f32,
    pub height: f32,
}

impl Sprite {
    fn read(sprite: &NativeSprite, images: &ScriptAssets<Image>) -> Self {
        let size = sprite.custom_size.unwrap_or_default();
        let rect = sprite.rect.unwrap_or_default();
        Self {
            image: images.key_for(&sprite.image).unwrap_or_default(),
            tint: sprite.color.into(),
            region: SpriteRegion {
                x: rect.min.x,
                y: rect.min.y,
                width: rect.width(),
                height: rect.height(),
            },
            width: size.x,
            height: size.y,
        }
    }

    fn apply(self, sprite: &mut NativeSprite, images: &ScriptAssets<Image>) {
        // An unregistered native image reads as empty. Preserve it when
        // changing unrelated fields. Never install a foreign or stale ID.
        if let Some(image) = images.resolve(self.image) {
            sprite.image = image;
        } else if self.image == AssetId::default() && images.key_for(&sprite.image).is_some() {
            sprite.image = Default::default();
        }
        sprite.color = self.tint.into();
        let r = self.region;
        sprite.rect = (r.width > 0. && r.height > 0.)
            .then(|| Rect::new(r.x, r.y, r.x + r.width, r.y + r.height));
        sprite.custom_size =
            (self.width > 0. && self.height > 0.).then(|| Vec2::new(self.width, self.height));
    }
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct GlobalTransform {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct Visibility {
    pub hidden: PodBool,
    pub visible: PodBool,
}

impl From<Visibility> for NativeVisibility {
    fn from(view: Visibility) -> Self {
        if view.hidden.get() {
            Self::Hidden
        } else if view.visible.get() {
            Self::Visible
        } else {
            Self::Inherited
        }
    }
}

// Camera2d is a zero-sized marker. The one-byte view keeps the span
// nonempty, and Bevy supplies Camera, Projection and the other requirements.
#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct Camera2d {
    pub present: PodBool,
}

#[repr(C)]
#[derive(Copy, Clone, CSharpPod)]
struct Camera {
    pub active: PodBool,
}

impl DynamicBuilder {
    /// Add the 2D component views, image loader, readiness check and named
    /// image registry. Supply the AssetServer from the destination app after
    /// installing Bevy's asset and image plugins. Includes register_transform.
    pub fn register_graphics(
        &mut self,
        server: &AssetServer,
    ) -> Result<ScriptAssets<Image>, Error> {
        self.register_transform()?;
        self.register_graphics_common(server)
    }

    pub(crate) fn register_graphics_common(
        &mut self,
        server: &AssetServer,
    ) -> Result<ScriptAssets<Image>, Error> {
        self.register_readonly_component_adapter::<NativeGlobal, GlobalTransform>(|global| {
            let p = global.translation();
            GlobalTransform {
                x: p.x,
                y: p.y,
                z: p.z,
            }
        })?;
        self.register_component_adapter_with_constructor::<NativeVisibility, Visibility>(
            |v| Visibility {
                hidden: (*v == NativeVisibility::Hidden).into(),
                visible: (*v == NativeVisibility::Visible).into(),
            },
            |v, view| *v = view.into(),
            NativeVisibility::from,
        )?;
        self.register_marker::<NativeCamera2d, Camera2d>(|_| Camera2d {
            present: true.into(),
        })?;
        self.register_component_adapter::<NativeCamera, Camera>(
            |c| Camera {
                active: c.is_active.into(),
            },
            |c, view| c.is_active = view.active.get(),
        )?;

        let images = self.register_asset_loader::<Image>(server, "image")?;
        let lookup = images.clone();
        self.host
            .register_function("is_image", move |id: AssetId| lookup.resolve(id).is_some())?;
        self.host.add_binding_source(include_str!("Graphics.cs"));
        let read = images.clone();
        let write = images.clone();
        let create = images.clone();
        self.register_component_adapter_with_constructor::<NativeSprite, Sprite>(
            move |sprite| Sprite::read(sprite, &read),
            move |sprite, view| view.apply(sprite, &write),
            move |view| {
                let mut sprite = NativeSprite::default();
                view.apply(&mut sprite, &create);
                sprite
            },
        )?;
        Ok(images)
    }
}
