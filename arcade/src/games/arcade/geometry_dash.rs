//! Game 3: Geometry Dash — 32/64-Bit HD zoomed-out neon canyon rhythm platformer featuring
//! 4 vehicles (3D beveled rotating Cube, Starfighter Ship, UFO Saucer, Diamond Wave),
//! multi-color plasma ribbon trail, spinning metallic toothed sawblades, jump-pad shockwave rings,
//! gravity & speed portals, and a wide 320+ unit ahead-preview!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::CardHud;
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_starfighter, HD_OUTLINE};
use crate::engine::hd_atlas::{draw_tiled_platform_hd, TileId};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec2, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_sphere, mesh_starfighter};
use crate::engine::scene::{AsciiScene, Camera3D, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::PopupManager;
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::arcade::{
    draw_bar_hd, draw_bottom_dock_3d, draw_gameover_overlay_3d, draw_help_overlay_3d,
    draw_start_overlay_3d, emit_glyph_3d, emit_mesh_rot, emit_pyramid_3d, emit_ring_3d,
    emit_world_particles_3d, hp_hearts, shake_offset_hd, CamZoom, DeathInfo, Phase, Stage,
    WorldParticles,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const GROUND_Y: f32 = 85.0;
const CEIL_Y: f32 = 13.0;
const PLAYER_X: f32 = 56.0;
const CUBE_GRAVITY: f32 = 265.0;
const CUBE_JUMP_VY: f32 = -92.0;
const SHIP_GRAVITY: f32 = 112.0;
const SECTOR_LEN: f32 = 1860.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cube,
    Ship,
    Ufo,
    Wave,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Cube => "КУБ",
            Mode::Ship => "КОРАБЛЬ",
            Mode::Ufo => "НЛО",
            Mode::Wave => "ВОЛНА",
        }
    }
    fn label_lang(self, lang: Lang) -> &'static str {
        match self {
            Mode::Cube => tr(lang, "КУБ", "CUBE"),
            Mode::Ship => tr(lang, "КОРАБЛЬ", "SHIP"),
            Mode::Ufo => tr(lang, "НЛО", "UFO"),
            Mode::Wave => tr(lang, "ВОЛНА", "WAVE"),
        }
    }
    fn accent(self) -> Rgb {
        match self {
            Mode::Cube => rgb(248, 206, 92),
            Mode::Ship => rgb(104, 222, 250),
            Mode::Ufo => rgb(124, 232, 168),
            Mode::Wave => rgb(224, 134, 252),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    SpikeFloor,
    SpikeCeil,
    Block,
    Sawblade,
    JumpPad,
    Orb,
    PortalShip,
    PortalUfo,
    PortalWave,
    PortalCube,
    PortalGravFlip,
    PortalGravNorm,
    PortalSpeed,
}

struct LevelItem {
    kind: ItemKind,
    x: f32, // world-distance coordinate along sector
    y: f32, // top Y for Block, base Y for Spike/JumpPad, center Y for Orb/Sawblade/Portal
    w: f32,
    h: f32,
    used: bool,
}

struct TrailPt {
    x: f32,
    y: f32,
    ttl: f32,
    col: Rgb,
}

struct PadShock {
    x: f32,
    y: f32,
    col: Rgb,
    ttl: f32,
    max_ttl: f32,
}

pub struct GeometryDash {
    w: usize,
    h: usize,
    world_w: f32,
    theme: Theme,
    lang: Lang,
    zoom: CamZoom,
    rng: Rng,
    phase: Phase,
    show_help: bool,

    // Player
    mode: Mode,
    py: f32,
    vy: f32,
    rot: f32,
    grav_dir: f32, // +1 normal, -1 ceiling-flipped
    speed_mult: f32,
    on_ground: bool,
    coyote_t: f32,
    jump_buf_t: f32,
    thrust_t: f32,
    hp: i32,
    invuln_t: f32,
    hit_flash: f32,

    // Progression
    t: f32,
    sector: i32,
    attempt: i32,
    dist: f32,
    base_speed: f32,
    score: i64,
    best: i64,
    ever_played: bool,
    hitstop: f32,
    shake: f32,

    items: Vec<LevelItem>,
    trail: Vec<TrailPt>,
    shocks: Vec<PadShock>,
    particles: WorldParticles,
    popups: PopupManager,
    death: DeathInfo,
}

impl GeometryDash {
    pub fn new(w: usize, h: usize) -> Self {
        let world_w = Stage::world_w_for(w, h);
        let mut g = Self {
            w: w.max(40),
            h: h.max(16),
            world_w,
            theme: THEMES[0],
            lang: Lang::Ru,
            zoom: CamZoom::new(1.0),
            rng: Rng::from_time(),
            phase: Phase::Start,
            show_help: false,
            mode: Mode::Cube,
            py: GROUND_Y - 7.0,
            vy: 0.0,
            rot: 0.0,
            grav_dir: 1.0,
            speed_mult: 1.0,
            on_ground: true,
            coyote_t: 0.0,
            jump_buf_t: 0.0,
            thrust_t: 0.0,
            hp: 3,
            invuln_t: 0.0,
            hit_flash: 0.0,
            t: 0.0,
            sector: 1,
            attempt: 1,
            dist: 0.0,
            base_speed: 98.0,
            score: 0,
            best: 0,
            ever_played: false,
            hitstop: 0.0,
            shake: 0.0,
            items: Vec::new(),
            trail: Vec::new(),
            shocks: Vec::new(),
            particles: WorldParticles::new(),
            popups: PopupManager::new(),
            death: DeathInfo::none(),
        };
        g.build_sector(1);
        g
    }

    fn build_sector(&mut self, sec: i32) {
        self.items.clear();
        self.dist = 0.0;
        self.grav_dir = 1.0;
        self.speed_mult = 1.0;
        self.base_speed = (98.0 + (sec - 1) as f32 * 9.0).min(138.0);

        let mut push = |kind: ItemKind, x: f32, y: f32, w: f32, h: f32| {
            self.items.push(LevelItem {
                kind,
                x,
                y,
                w,
                h,
                used: false,
            });
        };

        // --- PHRASE 1: Cube Groove with Jump Pad, Stepped Blocks, Golden Orb & Sawblade (140..500) ---
        push(ItemKind::SpikeFloor, 145.0, GROUND_Y, 12.0, 11.0);
        push(ItemKind::JumpPad, 200.0, GROUND_Y, 16.0, 4.0);
        push(ItemKind::SpikeFloor, 226.0, GROUND_Y, 12.0, 11.0);
        push(ItemKind::Block, 252.0, GROUND_Y - 22.0, 48.0, 22.0);
        push(ItemKind::Sawblade, 326.0, GROUND_Y - 9.0, 15.0, 15.0);
        push(ItemKind::Orb, 326.0, GROUND_Y - 34.0, 12.0, 12.0);
        push(ItemKind::Block, 366.0, GROUND_Y - 30.0, 52.0, 12.0);
        push(ItemKind::SpikeFloor, 444.0, GROUND_Y, 12.0, 11.0);
        push(ItemKind::SpikeFloor, 458.0, GROUND_Y, 12.0, 11.0);

        // --- PHRASE 2: Anti-Grav Ship Slalom with Spinning Sawblades (520..900) ---
        push(ItemKind::PortalShip, 512.0, 50.0, 12.0, 52.0);
        push(ItemKind::Block, 590.0, GROUND_Y - 26.0, 28.0, 26.0);
        push(ItemKind::Sawblade, 648.0, CEIL_Y + 12.0, 16.0, 16.0);
        push(ItemKind::Block, 712.0, CEIL_Y, 28.0, 25.0);
        push(ItemKind::Sawblade, 772.0, GROUND_Y - 12.0, 16.0, 16.0);
        push(ItemKind::SpikeCeil, 830.0, CEIL_Y, 12.0, 11.0);
        push(ItemKind::SpikeFloor, 848.0, GROUND_Y, 12.0, 11.0);

        // --- PHRASE 3: UFO Saucer Hop + Gravity Flip Gate (910..1280) ---
        push(ItemKind::PortalUfo, 905.0, 50.0, 12.0, 52.0);
        push(ItemKind::Block, 982.0, GROUND_Y - 24.0, 26.0, 24.0);
        push(ItemKind::Sawblade, 1044.0, 44.0, 16.0, 16.0);
        push(ItemKind::PortalSpeed, 1094.0, 50.0, 12.0, 52.0);
        push(ItemKind::Block, 1168.0, CEIL_Y, 28.0, 26.0);
        push(ItemKind::Sawblade, 1228.0, GROUND_Y - 14.0, 16.0, 16.0);

        // --- PHRASE 4: Razor Wave Zigzag Canyon (1290..1580) ---
        push(ItemKind::PortalWave, 1288.0, 50.0, 12.0, 52.0);
        push(ItemKind::Block, 1364.0, GROUND_Y - 28.0, 32.0, 28.0);
        push(ItemKind::Block, 1438.0, CEIL_Y, 32.0, 28.0);
        push(ItemKind::Sawblade, 1510.0, 50.0, 17.0, 17.0);

        // --- PHRASE 5: Cube Finale with Gravity Flip & Pad Bounce to 100%! (1585..1860) ---
        push(ItemKind::PortalCube, 1575.0, 50.0, 12.0, 52.0);
        if sec % 2 == 0 {
            push(ItemKind::PortalGravFlip, 1630.0, 50.0, 12.0, 52.0);
            push(ItemKind::SpikeCeil, 1692.0, CEIL_Y, 12.0, 11.0);
            push(ItemKind::PortalGravNorm, 1742.0, 50.0, 12.0, 52.0);
        } else {
            push(ItemKind::JumpPad, 1644.0, GROUND_Y, 16.0, 4.0);
            push(ItemKind::Sawblade, 1676.0, GROUND_Y - 10.0, 16.0, 16.0);
            push(ItemKind::Block, 1714.0, GROUND_Y - 24.0, 48.0, 24.0);
        }
        push(ItemKind::Orb, 1796.0, GROUND_Y - 30.0, 12.0, 12.0);
        push(ItemKind::SpikeFloor, 1802.0, GROUND_Y, 12.0, 11.0);
    }

    fn reset_run(&mut self, bump_attempt: bool) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.show_help = false;
        if bump_attempt {
            self.attempt += 1;
        }
        self.mode = Mode::Cube;
        self.sector = 1;
        self.py = GROUND_Y - 7.0;
        self.vy = 0.0;
        self.rot = 0.0;
        self.grav_dir = 1.0;
        self.speed_mult = 1.0;
        self.on_ground = true;
        self.coyote_t = 0.0;
        self.jump_buf_t = 0.0;
        self.thrust_t = 0.0;
        self.hp = 3;
        self.invuln_t = 0.0;
        self.hit_flash = 0.0;
        self.score = 0;
        self.hitstop = 0.0;
        self.shake = 0.0;
        self.trail.clear();
        self.shocks.clear();
        self.particles.clear();
        self.popups.clear();
        self.death = DeathInfo::none();
        self.build_sector(1);
    }

    fn stage_now(&self) -> Stage {
        Stage::from_dims(self.w, self.h, self.world_w)
    }

    fn push_popup_world(&mut self, wx: f32, wy: f32, text: impl Into<String>, fg: Rgb, bg: Rgb) {
        let st = self.stage_now();
        self.popups
            .push(st.cell_x(wx) as f32, st.cell_y(wy) as f32, text, fg, bg);
    }

    fn trigger_action(&mut self, sfx: &mut Sfx) {
        match self.mode {
            Mode::Ship => {
                self.vy = -46.0;
                self.thrust_t = 0.22;
                sfx.play(SfxKind::Jump);
                self.particles.directional(
                    &mut self.rng,
                    PLAYER_X - 8.0,
                    self.py + 1.0,
                    6,
                    std::f32::consts::PI,
                    0.35,
                    48.0,
                    rgb(246, 204, 96),
                    rgb(104, 218, 246),
                    10.0,
                );
                return;
            }
            Mode::Ufo => {
                self.vy = -64.0;
                self.thrust_t = 0.14;
                sfx.play(SfxKind::Boost);
                self.shocks.push(PadShock {
                    x: PLAYER_X,
                    y: self.py + 5.0,
                    col: rgb(124, 232, 168),
                    ttl: 0.24,
                    max_ttl: 0.24,
                });
                return;
            }
            Mode::Wave => {
                self.thrust_t = 0.25;
                sfx.play(SfxKind::Select);
                return;
            }
            Mode::Cube => {}
        }

        // Cube mode: check golden jump orb snap first!
        let mut orb_hit: Option<(f32, f32)> = None;
        for it in &mut self.items {
            if it.kind == ItemKind::Orb && !it.used {
                let sx = PLAYER_X + (it.x - self.dist);
                if (sx - PLAYER_X).abs() < 18.0 && (it.y - self.py).abs() < 19.0 {
                    it.used = true;
                    orb_hit = Some((sx, it.y));
                    break;
                }
            }
        }
        if let Some((ox, oy)) = orb_hit {
            self.vy = CUBE_JUMP_VY * 1.06 * self.grav_dir;
            self.on_ground = false;
            self.coyote_t = 0.0;
            self.score += 120;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Boost);
            self.shocks.push(PadShock {
                x: ox,
                y: oy,
                col: rgb(252, 224, 108),
                ttl: 0.30,
                max_ttl: 0.30,
            });
            self.particles.burst(
                &mut self.rng,
                ox,
                oy,
                16,
                56.0,
                rgb(254, 236, 154),
                rgb(104, 218, 246),
                20.0,
            );
            self.push_popup_world(ox, oy - 12.0, "ОРБ! +120", self.theme.bg, self.theme.gold);
            return;
        }

        // Standard rhythmic Cube jump (supports normal + flipped gravity!)
        if self.on_ground || self.coyote_t > 0.0 {
            self.vy = CUBE_JUMP_VY * self.grav_dir;
            self.on_ground = false;
            self.coyote_t = 0.0;
            sfx.play(SfxKind::Jump);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X,
                self.py + 6.0 * self.grav_dir,
                8,
                36.0,
                rgb(246, 204, 96),
                rgb(104, 218, 246),
                40.0 * self.grav_dir,
            );
        } else {
            self.jump_buf_t = 0.14;
        }
    }

    fn take_damage(&mut self, cause: &str, tip: &str, spot: (f32, f32), sfx: &mut Sfx) {
        if self.invuln_t > 0.0 || self.phase != Phase::Playing {
            return;
        }
        self.hp -= 1;
        self.invuln_t = 1.4;
        self.hit_flash = 0.16;
        self.hitstop = 0.055;
        self.shake = 1.0;
        self.particles.burst(
            &mut self.rng,
            PLAYER_X,
            self.py,
            24,
            68.0,
            rgb(232, 84, 102),
            rgb(246, 204, 96),
            65.0,
        );
        if self.hp <= 0 {
            self.phase = Phase::GameOver;
            self.best = self.best.max(self.score);
            self.death = DeathInfo {
                cause: cause.to_string(),
                tip: tip.to_string(),
                spot: Some(spot),
            };
            sfx.play(SfxKind::Crash);
        } else {
            sfx.play(SfxKind::Hit);
            self.push_popup_world(
                PLAYER_X,
                self.py - 18.0,
                "-1 ♥ НЕУЯЗВИМОСТЬ",
                self.theme.bg,
                self.theme.bad,
            );
        }
    }

    /// Renders a 3D faceted neon spike pointing up (`dir = -1`) or down (`dir = +1`).
    fn draw_hd_spike(&self, canvas: &mut PixelCanvas, hcx: f32, base_y: f32, s: f32, dir: f32) {
        let sx = s * 2.0;
        let tip_y = base_y + dir * s * 0.96;
        let left_f = [(hcx, tip_y), (hcx - sx * 0.42, base_y), (hcx, base_y)];
        let right_f = [(hcx, tip_y), (hcx, base_y), (hcx + sx * 0.42, base_y)];
        canvas.fill_poly_grad_hd(&left_f, rgb(255, 188, 198), rgb(228, 68, 92), Some(HD_OUTLINE));
        canvas.fill_poly_grad_hd(&right_f, rgb(208, 56, 82), rgb(112, 24, 44), Some(HD_OUTLINE));
        canvas.aa_line_hd(hcx, tip_y, hcx, base_y, rgb(255, 242, 246), 0.85);
    }

    /// Renders a spinning 32-bit metallic toothed sawblade with Phong crimson hub!
    fn draw_hd_sawblade(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, r_y: f32) {
        let rx = r_y * 2.0;
        let spin = self.t * 6.5;
        canvas.radial_glow_hd(hcx as i32, hcy as i32, (rx * 1.4) as i32, (r_y * 1.4) as i32, rgb(236, 76, 98), 0.25);

        // 8 sharp metallic teeth around gear perimeter
        let teeth = 8usize;
        let mut poly: [(f32, f32); 16] = [(0.0, 0.0); 16];
        for i in 0..teeth {
            let a0 = spin + (i as f32 / teeth as f32) * std::f32::consts::TAU;
            let a1 = a0 + std::f32::consts::TAU / (teeth as f32 * 2.0);
            poly[i * 2] = (hcx + a0.cos() * rx * 1.08, hcy + a0.sin() * r_y * 1.08);
            poly[i * 2 + 1] = (hcx + a1.cos() * rx * 0.68, hcy + a1.sin() * r_y * 0.68);
        }
        canvas.fill_poly_grad_hd(&poly, rgb(212, 224, 242), rgb(84, 98, 124), Some(HD_OUTLINE));
        // Dark machined inner ring + glowing crimson hub
        canvas.fill_ellipse_hd(hcx as i32, hcy as i32, (rx * 0.56) as i32, (r_y * 0.56) as i32, rgb(32, 38, 54));
        canvas.fill_sphere_hd(
            hcx as i32,
            hcy as i32,
            (r_y * 0.34).max(1.8),
            rgb(238, 78, 98),
            rgb(255, 226, 228),
            rgb(142, 30, 48),
            Some(HD_OUTLINE),
        );
    }

    /// Renders a 3D beveled rotating Cube hero!
    fn draw_hd_cube(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, r_y: f32, flash: Option<Rgb>) {
        let ca = self.rot.cos();
        let sa = self.rot.sin();
        let xf = |u: f32, v: f32| -> (f32, f32) {
            let wx = u * ca - v * sa;
            let wy = u * sa + v * ca;
            (hcx + wx * 2.0, hcy + wy)
        };
        let hi = flash.unwrap_or(rgb(254, 226, 118));
        let lo = flash.unwrap_or(rgb(208, 134, 44));
        let mid_hi = flash.unwrap_or(rgb(246, 198, 78));
        let mid_lo = flash.unwrap_or(rgb(174, 108, 36));
        let visor = flash.unwrap_or(rgb(104, 232, 255));

        canvas.radial_glow_hd(hcx as i32, hcy as i32, (r_y * 3.0) as i32, (r_y * 1.6) as i32, hi, 0.24);
        let outer = [xf(-r_y, -r_y), xf(r_y, -r_y), xf(r_y, r_y), xf(-r_y, r_y)];
        canvas.fill_poly_grad_hd(&outer, hi, lo, Some(HD_OUTLINE));

        let ir = r_y * 0.72;
        let inner = [xf(-ir, -ir), xf(ir, -ir), xf(ir, ir), xf(-ir, ir)];
        canvas.fill_poly_grad_hd(&inner, mid_hi, mid_lo, Some(HD_OUTLINE));

        // Crisp glowing geometric eyes & mouth!
        let (e1x, e1y) = xf(-r_y * 0.34, -r_y * 0.22);
        let (e2x, e2y) = xf(r_y * 0.34, -r_y * 0.22);
        let er = (r_y * 0.19).max(1.2);
        canvas.fill_ellipse_hd(e1x as i32, e1y as i32, (er * 2.0) as i32, er as i32, visor);
        canvas.fill_ellipse_hd(e2x as i32, e2y as i32, (er * 2.0) as i32, er as i32, visor);
        let (m0x, m0y) = xf(-r_y * 0.38, r_y * 0.30);
        let (m1x, m1y) = xf(r_y * 0.38, r_y * 0.30);
        canvas.aa_line_hd(m0x, m0y, m1x, m1y, visor, 0.95);
    }

    /// Renders a sleek 32-bit UFO saucer craft!
    fn draw_hd_ufo(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32, flash: Option<Rgb>) {
        let sx = s * 2.0;
        let hi = flash.unwrap_or(rgb(138, 242, 184));
        let lo = flash.unwrap_or(rgb(44, 134, 96));
        let glass = flash.unwrap_or(rgb(124, 232, 255));

        // Ventral hover glow
        canvas.radial_glow_hd(hcx as i32, (hcy + s * 0.35) as i32, (sx * 0.65) as i32, (s * 0.35) as i32, hi, 0.35);
        // Glass dome cockpit
        canvas.fill_sphere_hd(hcx as i32, (hcy - s * 0.24) as i32, (s * 0.38).max(2.0), glass, rgb(255, 255, 255), hi, Some(HD_OUTLINE));
        // Wide beveled metallic saucer rim
        let saucer = [
            (hcx - sx * 0.66, hcy + s * 0.04),
            (hcx - sx * 0.36, hcy - s * 0.14),
            (hcx + sx * 0.36, hcy - s * 0.14),
            (hcx + sx * 0.66, hcy + s * 0.04),
            (hcx + sx * 0.36, hcy + s * 0.28),
            (hcx - sx * 0.36, hcy + s * 0.28),
        ];
        canvas.fill_poly_grad_hd(&saucer, hi, lo, Some(HD_OUTLINE));
        // Running lights around saucer equator
        for k in -2..=2 {
            let lx = (hcx + k as f32 * sx * 0.22) as i32;
            canvas.fill_rect_hd(lx - 1, (hcy + s * 0.03) as i32, 2, 1, rgb(255, 246, 174));
        }
    }

    /// Renders a razor-sharp neon diamond Wave dart tilted along flight velocity!
    fn draw_hd_wave(&self, canvas: &mut PixelCanvas, hcx: f32, hcy: f32, s: f32, flash: Option<Rgb>) {
        let ang = (self.vy / 95.0).clamp(-0.75, 0.75);
        let ca = ang.cos();
        let sa = ang.sin();
        let xf = |u: f32, v: f32| -> (f32, f32) {
            let wx = u * ca - v * sa;
            let wy = u * sa + v * ca;
            (hcx + wx * 2.0, hcy + wy)
        };
        let hi = flash.unwrap_or(rgb(236, 152, 255));
        let lo = flash.unwrap_or(rgb(112, 52, 178));
        canvas.radial_glow_hd(hcx as i32, hcy as i32, (s * 2.2) as i32, (s * 1.2) as i32, hi, 0.42);
        let dart = [
            xf(s * 0.72, 0.0),
            xf(-s * 0.46, -s * 0.44),
            xf(-s * 0.22, 0.0),
            xf(-s * 0.46, s * 0.44),
        ];
        canvas.fill_poly_grad_hd(&dart, hi, lo, Some(HD_OUTLINE));
        let core = [xf(s * 0.42, 0.0), xf(-s * 0.10, -s * 0.16), xf(-s * 0.10, s * 0.16)];
        canvas.fill_poly_grad_hd(&core, rgb(255, 252, 255), rgb(134, 232, 255), None);
    }
}

impl Game for GeometryDash {
    fn title(&self) -> &str {
        "Geometry Dash"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(40);
        self.h = h.max(16);
        self.world_w = Stage::world_w_for(w, h);
    }

    fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(1) => self.on_key(Key::Space, sfx),
            HitAction::Custom(2) => self.on_key(Key::Restart, sfx),
            HitAction::Cell(_, _) => self.on_key(Key::Space, sfx),
            _ => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.zoom.handle_key(key) {
            return;
        }
        if key == Key::Help {
            self.show_help = !self.show_help;
            sfx.play(SfxKind::Select);
            return;
        }
        if self.show_help {
            if matches!(key, Key::Space | Key::Enter | Key::Esc) {
                self.show_help = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        match self.phase {
            Phase::Start => match key {
                Key::Space | Key::Enter => {
                    self.reset_run(false);
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::GameOver => match key {
                Key::Space | Key::Enter | Key::Restart => {
                    self.reset_run(true);
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
            Phase::Playing => match key {
                Key::Space | Key::Up | Key::Action => self.trigger_action(sfx),
                Key::Restart => {
                    self.reset_run(true);
                    sfx.play(SfxKind::Confirm);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, sfx: &mut Sfx) {
        self.t += dt;
        self.zoom.step(dt);
        if self.show_help {
            return;
        }
        self.particles.step(dt);
        self.popups.step(dt);
        self.shake = (self.shake - dt * 4.0).max(0.0);

        for sh in &mut self.shocks {
            sh.ttl -= dt;
        }
        self.shocks.retain(|s| s.ttl > 0.0);

        if self.phase == Phase::Start {
            return;
        }
        if self.phase != Phase::Playing {
            return;
        }
        if self.hitstop > 0.0 {
            self.hitstop -= dt;
            return;
        }

        self.invuln_t = (self.invuln_t - dt).max(0.0);
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.jump_buf_t = (self.jump_buf_t - dt).max(0.0);
        self.thrust_t = (self.thrust_t - dt).max(0.0);

        let cur_spd = self.base_speed * self.speed_mult;
        let dx = cur_spd * dt;
        self.dist += dx;
        self.score += (dx * 0.55) as i64;
        self.best = self.best.max(self.score);

        // Multi-color plasma ribbon trail points
        for td in &mut self.trail {
            td.x -= dx;
            td.ttl -= dt;
        }
        self.trail.retain(|td| td.ttl > 0.0);
        let rainbow = match ((self.t * 8.0) as usize) % 3 {
            0 => self.mode.accent(),
            1 => rgb(104, 224, 252),
            _ => rgb(236, 134, 248),
        };
        self.trail.push(TrailPt {
            x: PLAYER_X - 4.0,
            y: self.py,
            ttl: 0.34,
            col: rainbow,
        });
        if self.trail.len() > 36 {
            self.trail.remove(0);
        }

        // Physics by active vehicle mode
        let half_h = match self.mode {
            Mode::Cube => 7.0,
            Mode::Ship => 5.6,
            Mode::Ufo => 5.8,
            Mode::Wave => 4.8,
        };
        let prev_bot = self.py + half_h;
        let prev_top = self.py - half_h;

        match self.mode {
            Mode::Cube => {
                self.vy += CUBE_GRAVITY * self.grav_dir * dt;
                self.py += self.vy * dt;
            }
            Mode::Ship => {
                if self.thrust_t > 0.0 {
                    self.vy -= 152.0 * dt;
                } else {
                    self.vy += SHIP_GRAVITY * dt;
                }
                self.vy = self.vy.clamp(-56.0, 58.0);
                self.py += self.vy * dt;
            }
            Mode::Ufo => {
                self.vy += 175.0 * dt;
                self.vy = self.vy.clamp(-68.0, 74.0);
                self.py += self.vy * dt;
            }
            Mode::Wave => {
                self.vy = if self.thrust_t > 0.0 { -74.0 } else { 66.0 };
                self.py += self.vy * dt;
            }
        }

        // Floor / Ceiling clamps & Item collisions
        let mut grounded = false;
        let mut hit_info: Option<(&'static str, &'static str, (f32, f32))> = None;
        let mut mode_switch: Option<Mode> = None;
        let mut pad_bounce: Option<(f32, f32)> = None;
        let mut grav_switch: Option<f32> = None;
        let mut speed_boost = false;

        for i in 0..self.items.len() {
            let kind = self.items[i].kind;
            let sx = PLAYER_X + (self.items[i].x - self.dist);
            if sx < -60.0 || sx > self.world_w + 40.0 {
                continue;
            }
            let iy = self.items[i].y;
            let iw = self.items[i].w;
            let ih = self.items[i].h;

            match kind {
                ItemKind::Block => {
                    let bx0 = sx;
                    let bx1 = sx + iw;
                    let by0 = iy;
                    let by1 = iy + ih;
                    let px0 = PLAYER_X - 5.8;
                    let px1 = PLAYER_X + 5.8;
                    let py0 = self.py - half_h;
                    let py1 = self.py + half_h;
                    if px1 >= bx0 && px0 <= bx1 && py1 >= by0 && py0 <= by1 {
                        if self.grav_dir > 0.0 && self.vy >= 0.0 && prev_bot <= by0 + 6.0 {
                            self.py = by0 - half_h;
                            self.vy = 0.0;
                            grounded = true;
                        } else if (self.grav_dir < 0.0 || self.mode != Mode::Cube)
                            && self.vy <= 0.0
                            && prev_top >= by1 - 6.0
                        {
                            self.py = by1 + half_h;
                            self.vy = 0.0;
                            if self.grav_dir < 0.0 {
                                grounded = true;
                            }
                        } else {
                            hit_info = Some((
                                "Удар в торец неоновой платформы",
                                "Прыгай чуть раньше [Space], чтобы запрыгнуть на верхнюю грань!",
                                (bx0, self.py),
                            ));
                        }
                    }
                }
                ItemKind::SpikeFloor => {
                    if (sx - PLAYER_X).abs() < 6.8 && self.py + half_h > iy - 8.5 {
                        hit_info = Some((
                            "Налетел на лазерный шип",
                            "Прыгай по ритму [Space] или лови золотые орбы в воздухе!",
                            (sx, iy - 5.0),
                        ));
                    }
                }
                ItemKind::SpikeCeil => {
                    if (sx - PLAYER_X).abs() < 6.8 && self.py - half_h < iy + 8.5 {
                        hit_info = Some((
                            "Задел потолочный шип",
                            "Управляй высотой короткими нажатиями [Space]!",
                            (sx, iy + 5.0),
                        ));
                    }
                }
                ItemKind::Sawblade => {
                    let d = (sx - PLAYER_X).hypot(iy - self.py);
                    if d < (iw * 0.45 + half_h * 0.72) {
                        hit_info = Some((
                            "Столкновение с вращающейся пилой",
                            "Пролетай над или под пилой — используй трамплины и орбы!",
                            (sx, iy),
                        ));
                    }
                }
                ItemKind::JumpPad => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 11.0 && (self.py + half_h) >= iy - 6.0 {
                        self.items[i].used = true;
                        pad_bounce = Some((sx, iy));
                    }
                }
                ItemKind::PortalShip => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Ship);
                    }
                }
                ItemKind::PortalUfo => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Ufo);
                    }
                }
                ItemKind::PortalWave => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Wave);
                    }
                }
                ItemKind::PortalCube => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        mode_switch = Some(Mode::Cube);
                    }
                }
                ItemKind::PortalGravFlip => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        grav_switch = Some(-1.0);
                    }
                }
                ItemKind::PortalGravNorm => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        grav_switch = Some(1.0);
                    }
                }
                ItemKind::PortalSpeed => {
                    if !self.items[i].used && (sx - PLAYER_X).abs() < 9.0 {
                        self.items[i].used = true;
                        speed_boost = true;
                    }
                }
                ItemKind::Orb => {}
            }
        }

        if let Some((px_b, py_b)) = pad_bounce {
            self.vy = CUBE_JUMP_VY * 1.24 * self.grav_dir;
            self.on_ground = false;
            self.score += 100;
            self.best = self.best.max(self.score);
            sfx.play(SfxKind::Boost);
            self.shocks.push(PadShock {
                x: px_b,
                y: py_b - 2.0,
                col: rgb(252, 212, 86),
                ttl: 0.34,
                max_ttl: 0.34,
            });
            self.particles.burst(
                &mut self.rng,
                px_b,
                py_b - 3.0,
                16,
                62.0,
                rgb(252, 212, 86),
                rgb(104, 224, 252),
                20.0,
            );
            self.push_popup_world(px_b, py_b - 16.0, "ТРАМПЛИН! +100", self.theme.bg, self.theme.gold);
        }

        if self.py + half_h >= GROUND_Y {
            self.py = GROUND_Y - half_h;
            self.vy = self.vy.min(0.0);
            if self.grav_dir > 0.0 {
                grounded = true;
            }
        }
        if self.py - half_h <= CEIL_Y {
            self.py = CEIL_Y + half_h;
            self.vy = self.vy.max(0.0);
            if self.grav_dir < 0.0 {
                grounded = true;
            }
        }
        self.on_ground = grounded;
        if grounded {
            self.coyote_t = 0.09;
            // Snap cube cleanly to nearest 90° on ground
            let snap = std::f32::consts::FRAC_PI_2;
            self.rot = (self.rot / snap).round() * snap;
            if self.mode == Mode::Cube && self.jump_buf_t > 0.0 {
                self.jump_buf_t = 0.0;
                self.trigger_action(sfx);
            }
        } else {
            self.coyote_t = (self.coyote_t - dt).max(0.0);
            if self.mode == Mode::Cube {
                self.rot += dt * 7.8 * self.grav_dir;
            }
        }

        if let Some(nm) = mode_switch {
            self.mode = nm;
            self.grav_dir = 1.0;
            self.vy = 0.0;
            sfx.play(SfxKind::Confirm);
            let col = nm.accent();
            self.shocks.push(PadShock {
                x: PLAYER_X,
                y: self.py,
                col,
                ttl: 0.34,
                max_ttl: 0.34,
            });
            self.particles.burst(&mut self.rng, PLAYER_X, self.py, 22, 64.0, col, rgb(246, 248, 252), 0.0);
            self.push_popup_world(
                PLAYER_X + 14.0,
                self.py - 16.0,
                format!("ПОРТАЛ: {}!", nm.label()),
                self.theme.bg,
                col,
            );
        }
        if let Some(ng) = grav_switch {
            self.grav_dir = ng;
            self.vy = ng * 34.0;
            sfx.play(SfxKind::Boost);
            let col = if ng < 0.0 { rgb(196, 128, 252) } else { rgb(248, 206, 92) };
            self.push_popup_world(
                PLAYER_X + 12.0,
                self.py - 12.0,
                if ng < 0.0 { "ГРАВИТАЦИЯ ↑!" } else { "ГРАВИТАЦИЯ ↓" },
                self.theme.bg,
                col,
            );
        }
        if speed_boost {
            self.speed_mult = 1.28;
            sfx.play(SfxKind::Boost);
            self.push_popup_world(PLAYER_X + 12.0, self.py - 14.0, "ГИПЕР-СКОРОСТЬ ×1.3!", self.theme.bg, rgb(248, 178, 72));
        }

        if let Some((c, tip, spot)) = hit_info {
            self.take_damage(c, tip, spot, sfx);
        }

        // Sector complete!
        if self.dist >= SECTOR_LEN {
            self.sector += 1;
            self.mode = Mode::Cube;
            self.score += 900;
            self.best = self.best.max(self.score);
            self.hp = (self.hp + 1).min(3);
            sfx.play(SfxKind::Win);
            self.particles.burst(
                &mut self.rng,
                PLAYER_X + 18.0,
                48.0,
                36,
                82.0,
                rgb(246, 204, 96),
                rgb(104, 218, 246),
                35.0,
            );
            let sec_n = self.sector;
            self.build_sector(sec_n);
            self.push_popup_world(
                self.world_w * 0.48,
                28.0,
                format!("СЕКТОР {} ОТКРЫТ! +900 · +1 ♥", sec_n),
                self.theme.bg,
                self.theme.good,
            );
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let th = &self.theme;
        let st = Stage::from_canvas(canvas, self.world_w);
        let (sx_hd, sy_hd) = shake_offset_hd(self.shake, self.t, st.scale);
        let hdw = canvas.hdw as i32;
        let ground_y = st.hpx_y(GROUND_Y) + sy_hd;
        let ceil_y = st.hpx_y(CEIL_Y) + sy_hd;
        let ground_i = ground_y.round() as i32;
        let ceil_i = ceil_y.round() as i32;

        // 1. Zoomed-Out Neon Canyon Parallax with 128-BPM pulse!
        let beat = ((self.t * (128.0 / 60.0) * std::f32::consts::PI).sin().abs()).powi(4);
        let mode_acc = self.mode.accent();
        let sky_top = lerp_rgb(rgb(9, 12, 24), scale_rgb(mode_acc, 0.16), 0.35);
        let sky_bot = lerp_rgb(rgb(18, 24, 42), scale_rgb(mode_acc, 0.28), 0.25 + beat * 0.22);
        canvas.fill_rect_grad_v_hd(0, st.top_px, hdw, (ground_i - st.top_px).max(8), sky_top, sky_bot);

        // Far neon canyon mountain ridge (parallax 0.16)
        let span_h = (ground_i - ceil_i).max(16) as f32;
        let ridge_step = 72i32;
        let far_shift = (self.dist * 0.22) as i32;
        let far_top = lerp_rgb(rgb(24, 30, 52), scale_rgb(mode_acc, 0.34), 0.25 + beat * 0.15);
        let far_bot = rgb(13, 17, 30);
        for i in -1..=(hdw / ridge_step + 2) {
            let idx = i + far_shift.div_euclid(ridge_step);
            let h_hash = ((idx.wrapping_mul(2654435761u32 as i32)) as u32) >> 22;
            let peak_h = span_h * (0.28 + (h_hash as f32 / 1024.0) * 0.34);
            let x0 = (i * ridge_step - far_shift.rem_euclid(ridge_step)) as f32;
            let tri = [
                (x0 - 12.0, ground_y),
                (x0 + ridge_step as f32 * 0.5, ground_y - peak_h),
                (x0 + ridge_step as f32 + 12.0, ground_y),
            ];
            canvas.fill_poly_grad_hd(&tri, far_top, far_bot, None);
            canvas.aa_line_hd(tri[0].0, tri[0].1, tri[1].0, tri[1].1, scale_rgb(mode_acc, 0.38), 0.55);
        }

        // Near angular canyon spires (parallax 0.40)
        let near_step = 56i32;
        let near_shift = (self.dist * 0.55) as i32;
        for i in -1..=(hdw / near_step + 2) {
            let idx = i + near_shift.div_euclid(near_step);
            let h_hash = ((idx.wrapping_mul(1103515245)) as u32) >> 22;
            let ph = span_h * (0.14 + (h_hash as f32 / 1024.0) * 0.20);
            let x0 = (i * near_step - near_shift.rem_euclid(near_step)) as f32;
            let mesa = [
                (x0, ground_y),
                (x0 + 10.0, ground_y - ph),
                (x0 + near_step as f32 - 14.0, ground_y - ph),
                (x0 + near_step as f32 - 4.0, ground_y),
            ];
            canvas.fill_poly_grad_hd(&mesa, rgb(22, 28, 46), rgb(12, 15, 26), None);
        }

        // Crisp subtle geometric grid lines
        let grid_step = (32.0 * st.scale).round().max(20.0) as i32;
        let g_shift = (self.dist * 0.45 * st.hdw / self.world_w) as i32;
        let grid_col = lerp_rgb(rgb(24, 30, 48), scale_rgb(mode_acc, 0.32), beat * 0.35);
        let mut gx = -(g_shift.rem_euclid(grid_step));
        while gx < hdw {
            canvas.fill_rect_alpha_hd(gx, ceil_i, 1, (ground_i - ceil_i).max(1), grid_col, 0.38);
            gx += grid_step;
        }

        // Ceiling & Floor Neon Rails
        canvas.fill_rect_grad_v_hd(0, st.top_px, hdw, (ceil_i - st.top_px).max(2), rgb(14, 18, 30), rgb(22, 28, 44));
        canvas.fill_rect_hd(0, ceil_i, hdw, 2, if self.mode != Mode::Cube || self.grav_dir < 0.0 { mode_acc } else { rgb(56, 70, 96) });
        let deck_h = (st.bot_px - ground_i).max(4);
        canvas.fill_rect_grad_v_hd(0, ground_i, hdw, deck_h, rgb(28, 35, 54), rgb(12, 16, 26));
        draw_tiled_platform_hd(canvas, 0, ground_i, hdw, deck_h.min(14), TileId::CyberPlatform, g_shift);
        canvas.fill_rect_hd(0, ground_i, hdw, 2, mode_acc);

        // 2. Sector progress gauge cleanly along top rail
        let pct = ((self.dist / SECTOR_LEN) * 100.0).clamp(0.0, 100.0);
        let bar_w = (hdw / 3).clamp(52, 190);
        let bar_x = (hdw - bar_w) / 2;
        draw_bar_hd(
            canvas,
            bar_x,
            st.top_px + 2,
            bar_w,
            2,
            pct / 100.0,
            rgb(104, 218, 246),
            rgb(246, 204, 96),
            rgb(26, 32, 46),
        );
        let prog_lbl = format!(
            "СЕКТОР {} · {}% · ПОПЫТКА #{}",
            self.sector, pct as i32, self.attempt
        );
        canvas.put_text_centered(0, canvas.w, ((st.top_px + 5) / 2) as usize, &prog_lbl, th.text, None, true);

        // 3. Level Items: Beveled Blocks, 3D Spikes, Spinning Sawblades, Jump Pads, Orbs, Portals!
        let spike_s = st.entity_size(0.11);
        for it in &self.items {
            let sx_w = PLAYER_X + (it.x - self.dist);
            if sx_w < -60.0 || sx_w > self.world_w + 35.0 {
                continue;
            }
            let x_hd = st.hpx_x(sx_w) + sx_hd;
            match it.kind {
                ItemKind::Block => {
                    let y_hd = st.hpx_y(it.y) + sy_hd;
                    let w_hd = st.hlen_x(it.w).round() as i32;
                    let h_hd = st.hlen_y(it.h).round() as i32;
                    let x0 = x_hd.round() as i32;
                    let y0 = y_hd.round() as i32;
                    canvas.fill_rect_grad_v_hd(x0, y0, w_hd, h_hd, rgb(42, 56, 82), rgb(18, 25, 40));
                    canvas.stroke_rect_hd(x0, y0, w_hd, h_hd, rgb(104, 212, 246));
                    canvas.fill_rect_hd(x0 + 2, y0 + 1, (w_hd - 4).max(1), 1, rgb(238, 246, 255));
                }
                ItemKind::SpikeFloor => {
                    self.draw_hd_spike(canvas, x_hd, st.hpx_y(it.y) + sy_hd, spike_s, -1.0);
                }
                ItemKind::SpikeCeil => {
                    self.draw_hd_spike(canvas, x_hd, st.hpx_y(it.y) + sy_hd, spike_s, 1.0);
                }
                ItemKind::Sawblade => {
                    let cy = st.hpx_y(it.y) + sy_hd;
                    let r_y = st.hlen_y(it.h * 0.5).clamp(4.0, 12.0);
                    self.draw_hd_sawblade(canvas, x_hd, cy, r_y);
                }
                ItemKind::JumpPad => {
                    let py = st.hpx_y(it.y) + sy_hd;
                    let pw = st.hlen_x(it.w);
                    let pulse = 0.75 + 0.25 * (self.t * 10.0).sin();
                    canvas.radial_glow_hd(x_hd as i32, (py - 2.0) as i32, (pw * 0.9) as i32, 6, rgb(252, 214, 86), 0.40 * pulse);
                    let pad = [
                        (x_hd - pw * 0.5, py),
                        (x_hd - pw * 0.36, py - 4.0),
                        (x_hd + pw * 0.36, py - 4.0),
                        (x_hd + pw * 0.5, py),
                    ];
                    canvas.fill_poly_grad_hd(&pad, rgb(255, 236, 134), rgb(232, 146, 48), Some(HD_OUTLINE));
                }
                ItemKind::Orb => {
                    let cy = st.hpx_y(it.y) + sy_hd;
                    let r = (st.h_px * 0.042).clamp(3.0, 5.2);
                    let ring_r = r * (1.55 + 0.25 * (self.t * 8.0).sin());
                    let col = if it.used { rgb(84, 96, 118) } else { rgb(252, 214, 92) };
                    canvas.stroke_ellipse_hd(x_hd as i32, cy as i32, (ring_r * 2.0) as i32, ring_r as i32, col);
                    if !it.used {
                        canvas.radial_glow_hd(x_hd as i32, cy as i32, (ring_r * 2.4) as i32, (ring_r * 1.4) as i32, col, 0.35);
                        canvas.fill_sphere_hd(x_hd as i32, cy as i32, r, col, rgb(255, 255, 240), rgb(104, 224, 252), Some(HD_OUTLINE));
                    }
                }
                ItemKind::PortalShip
                | ItemKind::PortalUfo
                | ItemKind::PortalWave
                | ItemKind::PortalCube
                | ItemKind::PortalGravFlip
                | ItemKind::PortalGravNorm
                | ItemKind::PortalSpeed => {
                    let cy = st.hpx_y(it.y) + sy_hd;
                    let ph = st.hlen_y(it.h);
                    let pw = (st.h_px * 0.065).clamp(5.0, 10.0);
                    let (col, lbl) = match it.kind {
                        ItemKind::PortalShip => (rgb(104, 222, 250), "КОРАБЛЬ"),
                        ItemKind::PortalUfo => (rgb(124, 232, 168), "НЛО"),
                        ItemKind::PortalWave => (rgb(224, 134, 252), "ВОЛНА"),
                        ItemKind::PortalCube => (rgb(248, 206, 92), "КУБ"),
                        ItemKind::PortalGravFlip => (rgb(196, 126, 252), "ГРАВ ↑"),
                        ItemKind::PortalGravNorm => (rgb(248, 206, 92), "ГРАВ ↓"),
                        _ => (rgb(252, 168, 72), "×1.3 >>"),
                    };
                    canvas.radial_glow_hd(x_hd as i32, cy as i32, (pw * 2.2) as i32, (ph * 0.55) as i32, col, 0.28);
                    canvas.stroke_ellipse_hd(x_hd as i32, cy as i32, pw as i32, (ph * 0.5) as i32, col);
                    canvas.stroke_ellipse_hd(x_hd as i32, cy as i32, (pw * 0.65) as i32, (ph * 0.44) as i32, rgb(248, 252, 255));
                    let rr = (((cy - ph * 0.5 - 4.0).max(4.0)) as usize) / 2;
                    let cc = st.cell_x(sx_w).saturating_sub(lbl.chars().count() / 2).clamp(1, canvas.w.saturating_sub(10));
                    canvas.put_pill(cc, rr, lbl, th.bg, col, true);
                }
            }
        }

        // 4. Jump-Pad / Portal Shockwave Rings
        for sh in &self.shocks {
            let p = 1.0 - (sh.ttl / sh.max_ttl).clamp(0.0, 1.0);
            let rx = st.hpx_x(sh.x) + sx_hd;
            let ry = st.hpx_y(sh.y) + sy_hd;
            let rad_y = (st.h_px * (0.04 + p * 0.14)) as i32;
            canvas.stroke_ellipse_hd(rx as i32, ry as i32, rad_y * 2, rad_y, sh.col);
        }

        // 5. Multi-Color Plasma Ribbon Trail (`aa_line_hd` layered neon stream!)
        for pair in self.trail.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            let f = (b.ttl / 0.34).clamp(0.0, 1.0);
            let x0 = st.hpx_x(a.x) + sx_hd;
            let y0 = st.hpx_y(a.y) + sy_hd;
            let x1 = st.hpx_x(b.x) + sx_hd;
            let y1 = st.hpx_y(b.y) + sy_hd;
            canvas.aa_line_hd(x0, y0 - 1.0, x1, y1 - 1.0, b.col, 0.72 * f);
            canvas.aa_line_hd(x0, y0, x1, y1, rgb(248, 252, 255), 0.85 * f);
            canvas.aa_line_hd(x0, y0 + 1.0, x1, y1 + 1.0, b.col, 0.65 * f);
        }

        // 6. Sleek 32/64-Bit HD Craft (Cube / Ship / UFO / Wave!)
        let hx = st.hpx_x(PLAYER_X) + sx_hd;
        let hy = st.hpx_y(self.py) + sy_hd;
        let craft_s = st.entity_size(0.145);

        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let flash = if self.hit_flash > 0.0 {
                Some(rgb(252, 248, 240))
            } else {
                None
            };
            match self.mode {
                Mode::Cube => self.draw_hd_cube(canvas, hx, hy, craft_s * 0.48, flash),
                Mode::Ship => {
                    draw_hd_starfighter(
                        canvas,
                        hx,
                        hy,
                        craft_s * 0.92,
                        rgb(246, 250, 255),
                        rgb(76, 138, 198),
                        rgb(104, 228, 252),
                        if self.thrust_t > 0.0 { 1.35 } else { 0.65 },
                        self.t,
                        true,
                        flash,
                    );
                }
                Mode::Ufo => self.draw_hd_ufo(canvas, hx, hy, craft_s * 0.88, flash),
                Mode::Wave => self.draw_hd_wave(canvas, hx, hy, craft_s * 0.78, flash),
            }
        }

        // 7. HD Particles & Popups
        self.particles.render(canvas, &st, sx_hd, sy_hd);
        self.popups.render(canvas);

        // 8. Top Stats & Action Buttons
        let stats = [
            ("ОЧКИ", fmt_num(self.score), th.gold),
            ("СЕКТОР", format!("{} ({}%)", self.sector, pct as i32), th.accent2),
            ("РЕЖИМ", self.mode.label().to_string(), mode_acc),
            ("РЕКОРД", fmt_num(self.best), th.text),
        ];
        draw_top_stats(canvas, th, "GEOMETRY DASH", &stats, Some((self.hp, 3)));

        let action_lbl = match self.mode {
            Mode::Cube => "Прыжок / Орб",
            Mode::Ship => "Тяга вверх",
            Mode::Ufo => "Воздушный прыжок",
            Mode::Wave => "Зигзаг вверх",
        };
        let btns = match self.phase {
            Phase::Start => vec![
                ActionBtn::primary("Space", "Начать ритм", th.good),
                ActionBtn::normal("?", "Правила", th.accent2),
            ],
            Phase::Playing => vec![
                ActionBtn::primary("Space / ↑", action_lbl, mode_acc),
                ActionBtn::normal("R", "Быстрый рестарт", th.accent2),
                ActionBtn::normal("?", "Правила", th.muted),
            ],
            Phase::GameOver => vec![
                ActionBtn::primary("Space", "Ещё раз", th.good),
                ActionBtn::normal("Tab", "Другая игра", th.accent2),
            ],
        };
        draw_action_buttons(canvas, th, &btns);

        // 9. Overlays
        if self.phase == Phase::Start {
            let hero_top_row = ((hy - craft_s * 0.7).max(6.0) as usize) / 2;
            let pulse = 0.5 + 0.5 * (self.t * 4.5).sin();
            draw_here_marker(
                canvas,
                th,
                st.cell_x(PLAYER_X),
                hero_top_row.saturating_sub(2).max(2),
                "ТЫ ЗДЕСЬ",
                pulse,
            );
            draw_start_card(
                canvas,
                th,
                "GEOMETRY DASH",
                "Неоновый каньон, 4 режима (Куб/Корабль/НЛО/Волна), пилы и трамплины!",
                &[
                    ("▲ ПИЛЫ/ШИПЫ", rgb(232, 84, 102), "Перепрыгивай [Space / ↑] и облетай зубчатые диски"),
                    ("◎ ОРБ / ПАД", rgb(246, 204, 96), "Трамплины подбрасывают сами, орбы — по [Space]"),
                    ("║ ПОРТАЛЫ", rgb(104, 218, 246), "Меняют транспорт (Куб/Корабль/НЛО/Волна), гравитацию и скорость"),
                ],
                &[
                    ("Space / ↑", "Прыжок (Куб/НЛО), тяга (Корабль), зигзаг (Волна)"),
                    ("R", "Мгновенный рестарт попытки"),
                    ("?", "Открыть правила"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver {
            let spot_px = self.death.spot.map(|(wx, wy)| (st.px_x(wx), st.px_y(wy)));
            let score_line = format!(
                "Сектор {} ({}%)  ·  Счёт: {}  ·  Рекорд: {}",
                self.sector,
                pct as i32,
                fmt_num(self.score),
                fmt_num(self.best)
            );
            draw_gameover_card(
                canvas,
                th,
                "ПОПЫТКА ЗАВЕРШЕНА",
                &self.death.cause,
                &self.death.tip,
                &score_line,
                false,
                spot_px,
                self.t,
            );
        }

        if self.show_help {
            draw_help_card(
                canvas,
                th,
                "ПРАВИЛА · GEOMETRY DASH",
                &[
                    "• У тебя 3 сердца (♥ ♥ ♥) и 1.4 сек неуязвимости после столкновения.",
                    "• 4 режима транспорта: Куб (прыжок), Корабль (плавная тяга), НЛО (подскоки в воздухе), Волна (зигзаг).",
                    "• Золотые трамплины подбрасывают автоматически; золотые орбы в воздухе срабатывают по [Space].",
                    "• Фиолетовые порталы переворачивают гравитацию, оранжевые ускоряют трассу на ×1.3!",
                    "• Дойди до 100%, чтобы открыть следующий более быстрый сектор и вернуть +1 ♥!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        let th = self.theme;
        let lang = self.lang;
        let mode_acc = self.mode.accent();
        let beat = ((self.t * (128.0 / 60.0) * std::f32::consts::PI).sin().abs()).powi(4);
        scene.bg = lerp_rgb(rgb(9, 11, 22), scale_rgb(mode_acc, 0.14), 0.25 + beat * 0.18);

        let ceil_y3 = (GROUND_Y - CEIL_Y) / 14.0;
        let to_3d = |sx_w: f32, wy: f32, z: f32| -> Vec3 {
            let x3 = ((sx_w - PLAYER_X) / 16.5) - 3.4;
            let y3 = ((GROUND_Y - wy) / 14.0).clamp(0.0, ceil_y3 + 0.5);
            Vec3::new(x3, y3, z)
        };
        let hero_pos = to_3d(PLAYER_X, self.py, 0.0);

        // 1. 2.5D Angled Neon Rhythm Track Camera
        let mut cam = Camera3D::side_25d();
        cam.yaw = 0.22;
        cam.pitch = 0.22;
        cam.unit_px = 45.0;
        cam.zoom = self.zoom.cur;
        cam.target_zoom = self.zoom.target;
        cam.target = Vec3::new(1.5, 2.0 + (hero_pos.y - 1.2) * 0.14, -0.25);
        if self.shake > 0.005 {
            cam.shake = Vec2::new(
                (self.t * 58.0).sin() * self.shake * 8.0,
                (self.t * 47.0).cos() * self.shake * 5.0,
            );
        }
        scene.camera = cam;

        // 2. Beat-Pulsing Lighting & Player Glow
        scene.light_rig.key_dir = Vec3::new(-0.48, 0.76, 0.44).normalize();
        scene.light_rig.key_color = lerp_rgb(rgb(220, 232, 250), mode_acc, 0.28 + beat * 0.18);
        scene.light_rig.key_intensity = 0.86 + beat * 0.20;
        scene.light_rig.ambient_color = rgb(46, 56, 92);
        scene.light_rig.ambient_intensity = 0.28;
        scene.light_rig.shadow_tint = rgb(36, 32, 64);

        scene.add_light(PointLight {
            pos: hero_pos.add(Vec3::new(0.0, 0.2, 0.6)),
            color: mode_acc,
            radius: 4.8 + beat * 1.2,
            intensity: 1.55 + beat * 0.35,
        });
        scene.emit_world_glow(hero_pos, 1.45 + beat * 0.3, mode_acc, 0.28 + beat * 0.10);

        // Beat-pulsing track lights down the corridor
        for &lx in &[-1.0f32, 4.5, 9.5] {
            scene.add_light(PointLight {
                pos: Vec3::new(lx, 1.4, -0.8),
                color: mode_acc,
                radius: 4.4,
                intensity: 0.62 + beat * 0.65,
            });
        }

        // Cast shadows on floor track
        let h_sh = (1.0 - hero_pos.y * 0.12).clamp(0.4, 1.0);
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(hero_pos.x, 0.0, 0.0),
            radius: 0.68 * h_sh,
            height: 1.5,
        });

        // 3. Scrolling 3D Neon Floor Grid, Ceiling Rail & Beat-Pulsing Equalizer Pillars!
        let step_x = 0.62f32;
        let off_x = (self.dist / 16.5).rem_euclid(step_x);
        let base_ix = (self.dist / 16.5).div_euclid(step_x) as i32;
        for gz in -3..=3 {
            let z = gz as f32 * 0.58;
            for gx in -11..=15 {
                let x = gx as f32 * step_x - off_x;
                let wix = gx + base_ix;
                let edge = gz == -3 || gz == 3;
                let beat_line = wix.rem_euclid(4) == 0;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, 0.0, z),
                    normal: Vec3::UP,
                    base_color: if edge {
                        mode_acc
                    } else if beat_line {
                        lerp_rgb(rgb(84, 102, 148), mode_acc, 0.42 + beat * 0.35)
                    } else {
                        rgb(68, 80, 116)
                    },
                    ramp: if edge { MaterialRamp::Emissive } else { MaterialRamp::Stone },
                    emissive: if edge { 0.54 + beat * 0.24 } else if beat_line { 0.26 + beat * 0.22 } else { 0.11 },
                    glyph_override: if edge { Some(b'=') } else { None },
                    scale_mul: 1.0,
                });
            }
        }
        // Overhead neon ceiling corridor rails
        let ceil_active = self.mode != Mode::Cube || self.grav_dir < 0.0;
        for gz in [-1i32, 0, 1] {
            let z = gz as f32 * 0.85;
            for gx in -11..=15 {
                let x = gx as f32 * step_x - off_x;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, ceil_y3, z),
                    normal: Vec3::new(0.0, -1.0, 0.0),
                    base_color: if ceil_active { mode_acc } else { rgb(72, 86, 124) },
                    ramp: MaterialRamp::Emissive,
                    emissive: if ceil_active { 0.55 + beat * 0.25 } else { 0.18 },
                    glyph_override: Some(if gz == 0 { b'=' } else { b'-' }),
                    scale_mul: 0.90,
                });
            }
        }
        // Beat-pulsing neon equalizer pillars & geometric canyon spires (`z = -3.4..-4.4`)
        let spire_step = 2.4f32;
        let sp_scroll = self.dist * 0.024;
        let sp_off = sp_scroll.rem_euclid(spire_step);
        let sp_base = sp_scroll.div_euclid(spire_step) as i32;
        for si in -4..=6 {
            let idx = si + sp_base;
            let sx = si as f32 * spire_step - sp_off;
            let bars = 3 + ((idx.wrapping_mul(31).abs()) % 4) as i32;
            let eq_boost = if (idx & 1) == 0 { beat * 1.4 } else { (1.0 - beat) * 0.6 };
            for gy in 0..bars {
                let top = gy == bars - 1;
                let y = 0.28 + gy as f32 * (0.58 + eq_boost * 0.14);
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(sx, y, -3.2),
                    normal: Vec3::new(0.0, 0.1, 1.0).normalize(),
                    base_color: if top { mode_acc } else { lerp_rgb(rgb(54, 66, 106), mode_acc, 0.35) },
                    ramp: if top { MaterialRamp::Emissive } else { MaterialRamp::Masonry },
                    emissive: if top { 0.72 + beat * 0.25 } else { 0.18 + beat * 0.12 },
                    glyph_override: Some(if top { b'*' } else { b'#' }),
                    scale_mul: 1.02,
                });
            }
            emit_pyramid_3d(
                scene,
                Vec3::new(sx + 1.1, 0.0, -4.5),
                0.95,
                1.6 + ((idx.wrapping_mul(17).abs()) % 3) as f32 * 0.8,
                false,
                lerp_rgb(rgb(52, 64, 102), mode_acc, 0.28 + beat * 0.18),
                0.16 + beat * 0.14,
            );
        }

        // 4. Visible Level Items: 3D Spikes, Blocks, Sawblades, Jump Pads, Orbs, Portals!
        for it in &self.items {
            let sx_w = PLAYER_X + (it.x - self.dist);
            if sx_w < -36.0 || sx_w > self.world_w + 26.0 {
                continue;
            }
            match it.kind {
                ItemKind::Block => {
                    let bw = (it.w / 16.5).clamp(0.65, 4.2);
                    let bh = (it.h / 14.0).clamp(0.55, 2.4);
                    let p_top_left = to_3d(sx_w, it.y, 0.0);
                    let center = Vec3::new(p_top_left.x + bw * 0.5, p_top_left.y - bh * 0.5, 0.0);
                    let bx = mesh_box(bw, bh, 1.35, 3, rgb(84, 178, 242), MaterialRamp::Metal, 0.24 + beat * 0.10);
                    scene.emit_mesh(&bx, center, 0.0, 1.0, 0.86, None);
                    scene.add_shadow(ShadowCaster {
                        pos: Vec3::new(center.x, 0.0, 0.0),
                        radius: bw * 0.45,
                        height: center.y + bh * 0.5,
                    });
                }
                ItemKind::SpikeFloor => {
                    let sp = to_3d(sx_w, it.y, 0.0);
                    emit_pyramid_3d(scene, sp, 0.44, 0.92, false, rgb(242, 76, 102), 0.36 + beat * 0.16);
                    scene.emit_world_glow(sp.add(Vec3::new(0.0, 0.42, 0.0)), 0.85, rgb(242, 76, 102), 0.22);
                    scene.add_shadow(ShadowCaster { pos: sp, radius: 0.46, height: 0.95 });
                }
                ItemKind::SpikeCeil => {
                    let sp = to_3d(sx_w, it.y, 0.0);
                    emit_pyramid_3d(scene, sp, 0.44, 0.92, true, rgb(242, 76, 102), 0.36 + beat * 0.16);
                    scene.emit_world_glow(sp.add(Vec3::new(0.0, -0.42, 0.0)), 0.85, rgb(242, 76, 102), 0.22);
                }
                ItemKind::Sawblade => {
                    let cp = to_3d(sx_w, it.y, 0.0);
                    let r = (it.h / 28.0).clamp(0.45, 0.85);
                    let spin = self.t * 6.5;
                    for k in 0..10 {
                        let a = spin + (k as f32 / 10.0) * std::f32::consts::TAU;
                        let tp = cp.add(Vec3::new(a.cos() * r, a.sin() * r, 0.0));
                        emit_glyph_3d(scene, tp, if k % 2 == 0 { b'*' } else { b'X' }, rgb(216, 226, 244), 0.92, 255, 0.0, 0.0);
                    }
                    emit_glyph_3d(scene, cp, b'@', rgb(242, 78, 102), 1.10, 255, 1.0, 0.30);
                }
                ItemKind::JumpPad => {
                    let pp = to_3d(sx_w, it.y, 0.0);
                    for dx in [-0.35f32, 0.0, 0.35] {
                        scene.emit_world_cell(WorldCell {
                            pos: Vec3::new(pp.x + dx, pp.y + 0.14, 0.0),
                            normal: Vec3::UP,
                            base_color: rgb(252, 218, 92),
                            ramp: MaterialRamp::Emissive,
                            emissive: 0.92,
                            glyph_override: Some(b'^'),
                            scale_mul: 0.95,
                        });
                    }
                    scene.emit_world_glow(pp.add(Vec3::new(0.0, 0.25, 0.0)), 1.05, rgb(252, 214, 86), 0.32);
                }
                ItemKind::Orb => {
                    let op = to_3d(sx_w, it.y, 0.0);
                    let col = if it.used { rgb(92, 104, 128) } else { rgb(252, 216, 92) };
                    let sph = mesh_sphere(0.32, 20, col, MaterialRamp::Emissive, if it.used { 0.2 } else { 0.85 });
                    scene.emit_mesh(&sph, op, self.t * 3.0, 1.0, 0.80, None);
                    if !it.used {
                        scene.emit_world_glow(op, 1.15, col, 0.32);
                    }
                }
                ItemKind::PortalShip
                | ItemKind::PortalUfo
                | ItemKind::PortalWave
                | ItemKind::PortalCube
                | ItemKind::PortalGravFlip
                | ItemKind::PortalGravNorm
                | ItemKind::PortalSpeed => {
                    let pp = to_3d(sx_w, it.y, 0.0);
                    let pcol = match it.kind {
                        ItemKind::PortalShip => rgb(104, 222, 250),
                        ItemKind::PortalUfo => rgb(124, 232, 168),
                        ItemKind::PortalWave => rgb(224, 134, 252),
                        ItemKind::PortalCube => rgb(248, 206, 92),
                        ItemKind::PortalGravFlip => rgb(196, 126, 252),
                        ItemKind::PortalGravNorm => rgb(248, 206, 92),
                        _ => rgb(252, 168, 72),
                    };
                    for gy in -3..=3 {
                        let y = (pp.y + gy as f32 * 0.45).clamp(0.15, ceil_y3 - 0.15);
                        for dz in [-0.55f32, 0.55] {
                            scene.emit_world_cell(WorldCell {
                                pos: Vec3::new(pp.x, y, dz),
                                normal: Vec3::new(-1.0, 0.0, 0.0),
                                base_color: pcol,
                                ramp: MaterialRamp::Emissive,
                                emissive: 0.88,
                                glyph_override: Some(b'|'),
                                scale_mul: 0.95,
                            });
                        }
                    }
                    scene.add_light(PointLight {
                        pos: pp,
                        color: pcol,
                        radius: 4.2,
                        intensity: 1.25,
                    });
                    scene.emit_world_glow(pp, 1.7, pcol, 0.32);
                }
            }
        }

        // 5. Rhythmic Multi-Color Plasma Trail & Shockwave Rings
        for (i, td) in self.trail.iter().enumerate() {
            let f = (td.ttl / 0.34).clamp(0.0, 1.0);
            let tp = to_3d(td.x, td.y, 0.0);
            let ch = if i % 2 == 0 { b'=' } else { b'-' };
            emit_glyph_3d(scene, tp, ch, td.col, 0.78 + f * 0.25, (f * 230.0) as u8, 0.35 * f, 0.12 * f);
        }
        for sh in &self.shocks {
            let p = 1.0 - (sh.ttl / sh.max_ttl.max(0.01)).clamp(0.0, 1.0);
            let sp = to_3d(sh.x, sh.y, 0.0);
            emit_ring_3d(scene, sp, 0.4 + p * 1.4, 0.4 + p * 1.1, 12, b'*', sh.col, 0.85, ((1.0 - p) * 235.0) as u8);
        }

        // 6. Tumbling 3D Glowing Cube / Ship / UFO / Wave Player Vehicle!
        let blink_hide = self.invuln_t > 0.0 && ((self.t * 18.0) as i32 % 2 == 0);
        if !blink_hide {
            let tint = if self.hit_flash > 0.0 { Some(rgb(255, 250, 240)) } else { None };
            match self.mode {
                Mode::Cube => {
                    let cube = mesh_box(0.92, 0.92, 0.92, 4, mode_acc, MaterialRamp::Emissive, 0.42 + beat * 0.16);
                    emit_mesh_rot(
                        scene,
                        &cube,
                        hero_pos,
                        0.0,
                        0.0,
                        -self.rot * self.grav_dir,
                        1.0,
                        0.82,
                        tint,
                    );
                }
                Mode::Ship => {
                    let pitch = (-self.vy / 110.0).clamp(-0.55, 0.55);
                    let ship = mesh_starfighter(0.0, rgb(236, 248, 255), mode_acc);
                    emit_mesh_rot(scene, &ship, hero_pos, 0.0, std::f32::consts::FRAC_PI_2, pitch, 0.88, 0.80, tint);
                }
                Mode::Ufo => {
                    let dome = mesh_sphere(0.42, 32, mode_acc, MaterialRamp::Emissive, 0.55);
                    scene.emit_mesh(&dome, hero_pos.add(Vec3::new(0.0, 0.12, 0.0)), self.t * 2.0, 1.0, 0.82, tint);
                    emit_ring_3d(scene, hero_pos, 0.72, 0.72, 12, b'=', rgb(246, 252, 238), 0.90, 255);
                }
                Mode::Wave => {
                    let tilt = (-self.vy / 100.0).clamp(-0.70, 0.70);
                    let dart = mesh_box(0.86, 0.42, 0.42, 3, mode_acc, MaterialRamp::Emissive, 0.62);
                    emit_mesh_rot(scene, &dart, hero_pos, 0.0, 0.0, tilt, 1.0, 0.85, tint);
                }
            }
        }

        emit_world_particles_3d(&self.particles, scene, |wx, wy| to_3d(wx, wy, 0.08));

        // 7. Playfield Click Target (BEFORE HUD buttons!)
        scene.push_hit(HitRegion {
            x: 0.0,
            y: 0.08,
            w: 1.0,
            h: 0.82,
            action: HitAction::Custom(1),
            hover_label: Some(tr(lang, "Прыжок / Полёт", "Jump / Fly").to_string()),
        });

        // 8. Bilingual Top Bar + Sector Progress Gauge
        let pct = ((self.dist / SECTOR_LEN) * 100.0).clamp(0.0, 100.0);
        let top_left = format!("GEOMETRY DASH  {}", hp_hearts(self.hp, 3));
        let top_center = format!(
            "{}: {}  ·  {} {} ({}%)  ·  {}  ·  #{}",
            tr(lang, "Очки", "Score"),
            fmt_num(self.score),
            tr(lang, "Сектор", "Sector"),
            self.sector,
            pct as i32,
            self.mode.label_lang(lang),
            self.attempt
        );
        let top_right = format!(
            "{} {}  ·  {}%",
            tr(lang, "Рекорд:", "Best:"),
            fmt_num(self.best),
            (self.zoom.cur * 100.0).round() as i32
        );
        CardHud::top_bar(scene, th, top_left, top_center, top_right);

        // Sector progress bar
        scene.hud_box(HudBox {
            x: 0.28,
            y: 0.086,
            w: 0.44,
            h: 0.016,
            bg: rgb(18, 22, 36),
            border: Some(mode_acc),
            alpha: 0.85,
            radius: 3.0,
        });
        if pct > 0.5 {
            scene.hud_box(HudBox {
                x: 0.282,
                y: 0.088,
                w: 0.436 * (pct / 100.0),
                h: 0.012,
                bg: mode_acc,
                border: None,
                alpha: 0.96,
                radius: 2.0,
            });
        }

        // Bottom Dock + Clickable Jump / Restart Buttons
        draw_bottom_dock_3d(scene, th);
        let by = 0.917;
        let bh = 0.056;
        let act_label = match self.mode {
            Mode::Cube => tr(lang, "▲ ПРЫЖОК / ОРБ [Space]", "▲ JUMP / ORB [Space]"),
            Mode::Ship => tr(lang, "🚀 ТЯГА ВВЕРХ [Space]", "🚀 THRUST UP [Space]"),
            Mode::Ufo => tr(lang, "🛸 ПОДСКОК [Space]", "🛸 AIR HOP [Space]"),
            Mode::Wave => tr(lang, "⚡ ЗИГЗАГ [Space]", "⚡ WAVE UP [Space]"),
        };
        scene.hud_button(
            0.025,
            by,
            0.34,
            bh,
            act_label,
            HitAction::Custom(1),
            mode_acc,
            !self.on_ground || self.thrust_t > 0.0,
        );
        scene.hud_button(
            0.385,
            by,
            0.24,
            bh,
            tr(lang, "↻ РЕСТАРТ ПОПЫТКИ [R]", "↻ QUICK RESTART [R]"),
            HitAction::Custom(2),
            th.accent2,
            false,
        );
        scene.hud_text(HudText {
            x: 0.77,
            y: by + bh * 0.5,
            text: format!(
                "{} {}%",
                tr(lang, "ПРОГРЕСС:", "PROGRESS:"),
                pct as i32
            ),
            color: th.gold,
            size: 13.0,
            bold: true,
            align: HudAlign::Center,
        });
        scene.hud_button(
            0.915,
            by,
            0.06,
            bh,
            "?",
            HitAction::Key(Key::Help),
            th.accent2,
            self.show_help,
        );

        // 9. Bilingual Start / GameOver / Help Overlays
        if self.phase == Phase::Start {
            let tips = [
                tr(
                    lang,
                    "[Space / ↑ / Клик] Прыжок (Куб/НЛО), тяга (Корабль), зигзаг (Волна)",
                    "[Space / ↑ / Click] Jump (Cube/UFO), thrust (Ship), zigzag (Wave)",
                ),
                tr(
                    lang,
                    "Лови золотые орбы в воздухе, пролетай порталы и дойди до 100%!",
                    "Snap golden air orbs, pass mode/gravity portals & clear 100%!",
                ),
            ];
            draw_start_overlay_3d(
                scene,
                th,
                lang,
                "GEOMETRY DASH",
                tr(
                    lang,
                    "2.5D неоновая ритм-трасса — кувыркающийся 3D куб, шипы и порталы!",
                    "2.5D neon rhythm track — tumbling 3D cube, spikes & beat-lit portals!",
                ),
                &tips,
            );
        } else if self.phase == Phase::GameOver {
            let stats_line = format!(
                "{} {} ({}%)  ·  {}: {}  ·  {}: {}",
                tr(lang, "Сектор", "Sector"),
                self.sector,
                pct as i32,
                tr(lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(lang, "Рекорд", "Best"),
                fmt_num(self.best)
            );
            draw_gameover_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПОПЫТКА ЗАВЕРШЕНА", "ATTEMPT ENDED"),
                &self.death.cause,
                &self.death.tip,
                &stats_line,
            );
        }

        if self.show_help {
            let lines = [
                tr(
                    lang,
                    "• 3 жизни (♥♥♥) и 1.4 сек неуязвимости после столкновения.",
                    "• 3 hearts (♥♥♥) and 1.4s invulnerability after taking a hit.",
                ),
                tr(
                    lang,
                    "• 4 транспорта: Куб (прыжок), Корабль (тяга), НЛО (подскоки), Волна (зигзаг).",
                    "• 4 vehicles: Cube (jump), Ship (thrust), UFO (air hops), Wave (zigzag).",
                ),
                tr(
                    lang,
                    "• Золотые трамплины подбрасывают сами; золотые орбы срабатывают по [Space].",
                    "• Golden jump pads launch automatically; trigger air orbs with [Space].",
                ),
                tr(
                    lang,
                    "• Фиолетовые порталы переворачивают гравитацию, оранжевые дают ×1.3 скорость!",
                    "• Violet portals flip gravity; amber portals boost track speed to 1.3×!",
                ),
                tr(
                    lang,
                    "• [+/-] — плавный зум камеры. Дойди до 100%, чтобы открыть новый сектор!",
                    "• [+/-] — smooth camera zoom. Reach 100% to unlock the next sector!",
                ),
            ];
            draw_help_overlay_3d(
                scene,
                th,
                lang,
                tr(lang, "ПРАВИЛА · GEOMETRY DASH", "RULES · GEOMETRY DASH"),
                &lines,
            );
        }
    }

    fn score(&self) -> i64 {
        self.score
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_geometry_dash(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(GeometryDash::new(w, h))
}
