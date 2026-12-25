//! The shader programs of the port, compiled from WGSL at build time.
//!
//! The files in `wgsl/ipr` are IPR's own (MIT, see `wgsl/ipr/LICENSE`). The others are written for
//! this port. Every resource sits at the register with the number of its WGSL binding: textures and
//! storage buffers at `t<n>`, storage textures at `u<n>`, samplers at `s<n>`.

/// Which stage a program belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Vertex,
    Pixel,
    Compute,
}

/// One compiled entry point.
pub struct Program {
    pub name: &'static str,
    pub stage: Stage,
    /// Direct3D 11 bytecode, shader model 5.0. Empty when built for another system.
    pub dxbc: &'static [u8],
    #[cfg(wgsl)]
    pub wgsl: Wgsl,
}

/// Where a program is in [`MODULES`], and what it needs.
#[cfg(wgsl)]
pub struct Wgsl {
    pub module: usize,
    pub entry: &'static str,
    pub constants: &'static [(&'static str, f64)],
    /// Everything it uses, by its number. All of it is in group 0.
    pub bindings: &'static [(u32, Binding)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Binding {
    Texture,
    Sampler,
    /// Read only.
    Buffer,
    /// A level of a texture with [`Stage::Compute`].
    Written,
}

include!(concat!(env!("OUT_DIR"), "/programs.rs"));
