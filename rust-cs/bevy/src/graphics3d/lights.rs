use crate::{DynamicBuilder, graphics::Color};
use bevy::prelude::{DirectionalLight as Sun, PointLight as Point, SpotLight as Spot};
use rust_cs::{CSharpPod, Error};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct DirectionalLight {
    pub color: Color,
    pub illuminance: f32,
    pub shadow_maps: u32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct PointLight {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
    pub radius: f32,
    pub shadow_maps: u32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
struct SpotLight {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
    pub radius: f32,
    pub shadow_maps: u32,
    pub inner_angle: f32,
    pub outer_angle: f32,
}

fn apply_sun(light: &mut Sun, view: DirectionalLight) {
    light.color = view.color.into();
    light.illuminance = view.illuminance.max(0.);
    light.shadow_maps_enabled = view.shadow_maps != 0;
}

fn apply_point(light: &mut Point, view: PointLight) {
    light.color = view.color.into();
    light.intensity = view.intensity.max(0.);
    if view.range > 0. {
        light.range = view.range;
    }
    light.radius = view.radius.max(0.);
    light.shadow_maps_enabled = view.shadow_maps != 0;
}

fn apply_spot(light: &mut Spot, view: SpotLight) {
    light.color = view.color.into();
    light.intensity = view.intensity.max(0.);
    if view.range > 0. {
        light.range = view.range;
    }
    light.radius = view.radius.max(0.);
    light.shadow_maps_enabled = view.shadow_maps != 0;
    if view.inner_angle >= 0.
        && view.inner_angle < view.outer_angle
        && view.outer_angle < std::f32::consts::FRAC_PI_2
    {
        light.inner_angle = view.inner_angle;
        light.outer_angle = view.outer_angle;
    }
}

pub(super) fn register(builder: &mut DynamicBuilder) -> Result<(), Error> {
    builder.register_component_adapter_with_constructor::<Sun, DirectionalLight>(
        |light| DirectionalLight {
            color: light.color.into(),
            illuminance: light.illuminance,
            shadow_maps: light.shadow_maps_enabled.into(),
        },
        apply_sun,
        |view| {
            let mut light = Sun::default();
            apply_sun(&mut light, view);
            light
        },
    )?;
    builder.register_component_adapter_with_constructor::<Point, PointLight>(
        |light| PointLight {
            color: light.color.into(),
            intensity: light.intensity,
            range: light.range,
            radius: light.radius,
            shadow_maps: light.shadow_maps_enabled.into(),
        },
        apply_point,
        |view| {
            let mut light = Point::default();
            apply_point(&mut light, view);
            light
        },
    )?;
    builder.register_component_adapter_with_constructor::<Spot, SpotLight>(
        |light| SpotLight {
            color: light.color.into(),
            intensity: light.intensity,
            range: light.range,
            radius: light.radius,
            shadow_maps: light.shadow_maps_enabled.into(),
            inner_angle: light.inner_angle,
            outer_angle: light.outer_angle,
        },
        apply_spot,
        |view| {
            let mut light = Spot::default();
            apply_spot(&mut light, view);
            light
        },
    )?;
    builder.host.add_binding_source(include_str!("Lights.cs"));
    Ok(())
}
