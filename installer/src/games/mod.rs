//! Registry of all 37 native Rust V3 games — 0ms instant factory switching!

pub mod arcade;
pub mod cards;
pub mod crypto;
pub mod strategy;
pub mod tables;

use crate::engine::Game;

pub fn create_game(slug: &str, w: usize, h: usize) -> Box<dyn Game> {
    match slug {
        // Arcade (7)
        "cyber-runner" => arcade::create_cyber_runner(w, h),
        "katana-zero" => arcade::create_katana_zero(w, h),
        "geometry-dash" => arcade::create_geometry_dash(w, h),
        "space-blaster" => arcade::create_space_blaster(w, h),
        "vampire-shell" => arcade::create_vampire_shell(w, h),
        "typerunner-kinetic" => arcade::create_typerunner(w, h),
        "sigkill-rootkit" => arcade::create_sigkill(w, h),
        // Strategy & Roguelikes (6)
        "depth-000" => strategy::create_depth(w, h),
        "cargo-and-rust" => strategy::create_cargo_rust(w, h),
        "chrono-diff" => strategy::create_chrono_diff(w, h),
        "bureau-of-ash" => strategy::create_bureau_ash(w, h),
        "autowar-cell" => strategy::create_autowar_cell(w, h),
        "ashen-colony" => strategy::create_ashen_colony(w, h),
        // Cards & Deckbuilders (8)
        "blackjack" => cards::create_blackjack(w, h),
        "texas-holdem" => cards::create_texas_holdem(w, h),
        "baccarat" => cards::create_baccarat(w, h),
        "video-poker" => cards::create_video_poker(w, h),
        "three-card-poker" => cards::create_three_card_poker(w, h),
        "seka-ochko" => cards::create_seka_ochko(w, h),
        "symbolic-debt" => cards::create_symbolic_debt(w, h),
        "devils-ante" => cards::create_devils_ante(w, h),
        // Casino Tables & Dice (6)
        "roulette" => tables::create_roulette(w, h),
        "craps" => tables::create_craps(w, h),
        "sic-bo" => tables::create_sic_bo(w, h),
        "crazy-tty" => tables::create_crazy_tty(w, h),
        "liars-dice" => tables::create_liars_dice(w, h),
        "farkle-zonk" => tables::create_farkle_zonk(w, h),
        // Crypto & Totalisator (10)
        "crash-ascent" => crypto::create_crash_ascent(w, h),
        "mines-depth" => crypto::create_mines_depth(w, h),
        "tty-buckshot" => crypto::create_tty_buckshot(w, h),
        "degen-tick" => crypto::create_degen_tick(w, h),
        "plinko" => crypto::create_plinko(w, h),
        "dice-limbo" => crypto::create_dice_limbo(w, h),
        "tower-keno" => crypto::create_tower_climb(w, h),
        "turbo-roach" => crypto::create_turbo_roach(w, h),
        "tty-arena" => crypto::create_tty_arena(w, h),
        "scratch-tty" => crypto::create_scratch_tty(w, h),
        _ => cards::create_blackjack(w, h),
    }
}
