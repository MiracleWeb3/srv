//! Shared pure-Rust 3D ASCII game engine and 37-game arcade for SRV Desktop (GPUI)
//! and SRV Installer (TrueColor terminal). Zero external dependencies.

pub mod audio;
pub mod engine;
pub mod games;
pub mod i18n;
pub mod input;
pub mod sha256;

/// Back-compat module alias for migrated game files (`use crate::term::Key;`).
pub mod term {
    pub use crate::input::Key;
}

pub use audio::{Sfx, SfxKind};
pub use engine::builders::{CardHud, Table3D, World3D};
pub use engine::canvas::{EncodedCell, PixelCanvas};
pub use engine::catalog_art::{find_meta, GAMES};
pub use engine::lighting::{LightRig, MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
pub use engine::lobby::RoninDiorama;
pub use engine::particles::{Particle3D, ParticlePool3D};
pub use engine::scene::{
    AsciiScene, Camera3D, CameraMode, GlowQuad, GlyphInstance, HudAlign, HudBox, HudText,
    WorldBackdrop, WorldCell,
};
pub use engine::tty_render::{project_scene_to_cells, render_scene_to_ansi};
pub use engine::{
    add_rgb, lerp_rgb, rgb, scale_rgb, theme_index_by_key, unpack, Category, Game, GameMeta, Rgb,
    Rng, Theme, THEMES,
};
pub use games::create_game;
pub use i18n::{game_badge, game_controls, game_hook, game_long_desc, tr, Lang};
pub use input::{HeldKeys, HitAction, HitRegion, Key, MouseEvent};
