//! Frogurt: a real 3D frog mascot, drawn with wgpu.
//!
//! He is a mesh meshed from a distance field, lit by a baked studio environment and a physically
//! based shader (GGX, clear coat, velvet sheen, image-based light, neutral tone mapping), and
//! animated by a port of the supplied component's pose code. Nothing here knows about any UI: a
//! host gives `Renderer` a device and asks for frames.
//!
//! The pieces: `mesh` (shape), `env` (the baked room), `pose` (motion and the list of things to draw),
//! `gpu` (the renderer and its shader).

pub mod env;
pub mod gpu;
pub mod mesh;
pub mod pose;

pub use gpu::{Frame, Renderer};
pub use pose::{Animator, State};

/// His meshes, built once and shared by every frog and the renderer.
pub fn shapes() -> &'static mesh::Shapes {
    static SHAPES: std::sync::OnceLock<mesh::Shapes> = std::sync::OnceLock::new();
    SHAPES.get_or_init(mesh::Shapes::build)
}
