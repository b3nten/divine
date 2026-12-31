use rust_cs::{CSharp, CSharpPod, Error};

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
pub struct Position {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, CSharpPod)]
pub struct Velocity {
    pub x: f32,
    pub y: f32,
}

pub const SCRIPTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/batch");

pub fn host() -> Result<CSharp, Error> {
    let mut cs = CSharp::new();
    cs.register_pod::<Position>()?;
    cs.register_pod::<Velocity>()?;
    Ok(cs)
}
