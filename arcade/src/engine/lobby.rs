//! Live 60-120 FPS 3D ASCII Ronin Courtyard Diorama — 1-в-1 tribute to the reference reel!
//! Used as the Arcade Lobby hero canvas in both `srv-desktop` (GPU) and `srv-installer` (TTY).

use crate::engine::lighting::{PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_katana_arc, mesh_ronin, mesh_tree};
use crate::engine::particles::ParticlePool3D;
use crate::engine::scene::{AsciiScene, Camera3D, WorldBackdrop};
use crate::engine::{rgb, Rng, Theme};

pub struct RoninDiorama {
    pub time: f32,
    pub camera: Camera3D,
    pub auto_zoom: bool,
    pub slash_t: f32,
    pub ronin_pos: Vec3,
    pub ronin_yaw: f32,
    particles: ParticlePool3D,
    rng: Rng,
    ember_accum: f32,
}

impl Default for RoninDiorama {
    fn default() -> Self {
        Self::new()
    }
}

impl RoninDiorama {
    pub fn new() -> Self {
        let mut camera = Camera3D::isometric();
        camera.target = Vec3::new(0.0, 0.95, -0.35);
        camera.zoom = 1.72;
        camera.target_zoom = 1.72;
        Self {
            time: 0.0,
            camera,
            auto_zoom: true,
            slash_t: 0.0,
            ronin_pos: Vec3::new(0.0, 0.0, 0.4),
            ronin_yaw: -0.35,
            particles: ParticlePool3D::new(),
            rng: Rng::from_seed(0x524F_4E49_4E33_4421),
            ember_accum: 0.0,
        }
    }

    pub fn trigger_slash(&mut self) {
        self.slash_t = 1.0;
        self.particles.spawn_sparks(
            &mut self.rng,
            self.ronin_pos.add(Vec3::new(0.6, 1.0, 0.2)),
            28,
            rgb(255, 198, 86),
        );
    }

    pub fn adjust_zoom(&mut self, delta: f32) {
        self.auto_zoom = false;
        self.camera.adjust_zoom(delta);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.auto_zoom = false;
        self.camera.target.x = (self.camera.target.x - dx * 0.015).clamp(-6.0, 6.0);
        self.camera.target.z = (self.camera.target.z - dy * 0.015).clamp(-6.0, 6.0);
    }

    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;

        // Gentle Ronin patrol walk + periodic sword flourish across the stone terrace.
        let walk_x = (self.time * 0.42).sin() * 2.1;
        let vel_x = (self.time * 0.42).cos();
        self.ronin_pos.x = walk_x;
        self.ronin_pos.z = 0.45 + (self.time * 0.25).cos() * 0.35;
        self.ronin_yaw = if vel_x >= 0.0 { -0.25 } else { 2.85 };

        if self.slash_t > 0.0 {
            self.slash_t = (self.slash_t - dt * 2.4).max(0.0);
        } else if (self.time % 5.5) < dt {
            self.trigger_slash();
        }

        if self.auto_zoom {
            // Smooth cinematic close-up <-> courtyard zoom cycle matching the reference reel.
            let z_wave = 1.45 + 0.68 * (0.5 - 0.5 * (self.time * 0.34).cos());
            self.camera.target_zoom = z_wave;
            self.camera.target.x += (self.ronin_pos.x * 0.50 - self.camera.target.x) * (dt * 3.0);
        }
        self.camera.step(dt);

        self.ember_accum += dt;
        if self.ember_accum >= 0.09 {
            self.ember_accum = 0.0;
            self.particles
                .spawn_embers(&mut self.rng, self.ronin_pos, 4.8, 2);
        }
        self.particles.step(dt);
    }

    pub fn render(&self, scene: &mut AsciiScene, theme: Theme) {
        scene.camera = self.camera;
        // Moody nocturnal lighting matching the reel's palette.
        scene.light_rig.key_dir = Vec3::new(-0.74, 0.56, 0.36).normalize();
        scene.light_rig.key_color = rgb(232, 236, 248);
        scene.light_rig.key_intensity = 0.94;
        scene.light_rig.ambient_color = rgb(86, 94, 128);
        scene.light_rig.ambient_intensity = 0.30;
        scene.light_rig.shadow_tint = rgb(134, 72, 74);

        // Warm arched gothic window lights spilling golden pools onto the stone courtyard!
        let bay_w = 3.35f32;
        for bay in -3..=3 {
            let wx = (bay as f32 + 0.5) * bay_w;
            let flick = 0.93 + 0.07 * (self.time * 2.9 + bay as f32 * 1.7).sin();
            let glow_pos = Vec3::new(wx, 1.55, -2.55);
            scene.add_light(PointLight {
                pos: glow_pos,
                color: rgb(255, 192, 92),
                radius: 5.4,
                intensity: 1.30 * flick,
            });
            scene.emit_world_glow(glow_pos, 2.1, rgb(255, 186, 86), 0.16 * flick);
        }

        // Cast shadows from Ronin & flanking trees onto the stone courtyard grid.
        scene.add_shadow(ShadowCaster {
            pos: self.ronin_pos,
            radius: 0.95,
            height: 2.5,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(-4.8, 0.0, -1.45),
            radius: 1.55,
            height: 3.1,
        });
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(5.6, 0.0, -1.65),
            radius: 1.4,
            height: 2.8,
        });

        // Subtle warm light emitted by the Ronin's glowing katana.
        let blade_light = self.ronin_pos.add(Vec3::new(0.55, 1.25, 0.25));
        scene.add_light(PointLight {
            pos: blade_light,
            color: rgb(255, 194, 96),
            radius: 4.5,
            intensity: if self.slash_t > 0.0 { 1.85 } else { 1.05 },
        });
        scene.emit_world_glow(
            blade_light,
            if self.slash_t > 0.0 { 1.6 } else { 0.85 },
            rgb(255, 184, 92),
            if self.slash_t > 0.0 { 0.24 } else { 0.08 },
        );

        // 1. Edge-to-edge Moonlit Stone Courtyard + Gothic Hall Wall + Glowing Arched Windows + Roof + Fence!
        scene.backdrop = Some(WorldBackdrop::Courtyard {
            z_wall: -3.05,
            z_fence: 2.95,
            wall_h: 3.45,
            floor_col: rgb(164, 170, 196),
            wall_col: rgb(126, 134, 168),
            window_col: rgb(255, 194, 92),
            fence_col: rgb(134, 142, 204),
            finial_col: theme.gold,
            pulse: self.time,
        });

        // 2. Swaying turquoise foliage trees flanking the terrace.
        let tree_l = mesh_tree(self.time, rgb(118, 228, 190), rgb(104, 92, 86));
        scene.emit_mesh(&tree_l, Vec3::new(-4.8, 0.0, -1.45), 0.2, 1.24, 0.88, None);
        let tree_r = mesh_tree(self.time + 1.4, rgb(102, 212, 182), rgb(96, 86, 82));
        scene.emit_mesh(&tree_r, Vec3::new(5.6, 0.0, -1.65), -0.4, 1.10, 0.84, None);

        // 3. Sculpted sub-pixel 3D Ronin + active slash arc!
        let ronin = mesh_ronin(self.time, self.slash_t, rgb(232, 236, 248), rgb(255, 206, 132));
        scene.emit_mesh(&ronin, self.ronin_pos, self.ronin_yaw, 1.38, 0.74, None);

        if self.slash_t > 0.01 {
            let arc = mesh_katana_arc(self.slash_t, rgb(255, 214, 118));
            scene.emit_mesh(&arc, self.ronin_pos, self.ronin_yaw, 1.38, 0.82, None);
        }

        // 4. Drifting warm embers & sparks.
        self.particles.render(scene);
    }
}
